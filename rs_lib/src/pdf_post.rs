//! Pure-Rust PDF post-processor for `@pdfs/lambda-pdf`.
//!
//! Operates cleanly on Skia's standard PDF 1.4 output to add enterprise PDF
//! capabilities without pulling heavyweight PDF libraries into Wasm:
//! - True `/Subtype /Form` XObject deduplication via 1-page Skia sub-documents
//! - PDF/A-3b XMP metadata + Factur-X / ZUGFeRD extension schema
//! - PDF/UA-1 XMP metadata (`pdfuaid:part = 1`), `/DisplayDocTitle`, `/Tabs /S`
//! - Embedded file attachments (`/EmbeddedFiles` name tree + `/AF` array)
//! - PDF 2.0 AES-256 R=6 encryption (ISO 32000-2 Algorithm 2.A / 2.B)
//! - PAdES `/ByteRange` external digital signature placeholder reservation

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;

use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockEncrypt, KeyInit};
use aes::{Aes128, Aes256};
use base64::Engine;
use sha2::{Digest, Sha256, Sha384, Sha512};

use crate::layout::HeaderScope;
use crate::request::{PdfALevel, PdfAttachmentInput, PdfEncryptionInput};

/// Placement of a shared `/Subtype /Form` XObject on a specific emitted page.
#[derive(Debug, Clone)]
pub struct FormPlacement {
    /// 0-based index into the emitted PDF pages (order in `/Pages /Kids`).
    pub emitted_page_idx: usize,
    /// Distance in 72-DPI PDF points from the page's left edge to the form's left edge.
    pub left_pt: f32,
    /// Distance in 72-DPI PDF points from the page's top edge down to the form's top edge.
    /// Measured from the top because Skia rounds the emitted `/MediaBox` height, and page
    /// content is anchored to the top of that box.
    pub top_pt: f32,
}

/// A self-contained 1-page Skia PDF sub-document to transplant as a single
/// shared `/Subtype /Form` XObject across multiple pages.
#[derive(Debug, Clone)]
pub struct FormXObjectSpec {
    pub sub_pdf: Vec<u8>,
    pub width_pt: f32,
    pub height_pt: f32,
    pub placements: Vec<FormPlacement>,
    pub is_artifact: bool,
}

/// Attribute patch for a `/StructElem` node (works around `skia-safe 0.91.0`'s
/// `AttributeList` non-static `CString` UAF bug by emitting clean `/A` dicts in Rust).
#[derive(Debug, Clone)]
pub struct StructAttrPatch {
    pub marker: String,
    pub real_type: String,
    pub col_span: Option<i32>,
    pub row_span: Option<i32>,
    pub bbox: Option<[f32; 4]>,
    pub scope: Option<HeaderScope>,
    /// `/Contents` for the link annotations of a `Link` element that have none.
    pub link_contents: Option<String>,
}

/// Configuration for `post_process_pdf`.
pub struct PostProcessOptions<'a> {
    pub pdfa: PdfALevel,
    pub pdfua: bool,
    pub title: &'a str,
    pub creator: &'a str,
    pub attachments: &'a [PdfAttachmentInput],
    pub encryption: Option<&'a PdfEncryptionInput>,
    pub reserve_signature: bool,
    pub signature_contents_bytes: usize,
    pub form_xobjects: Vec<FormXObjectSpec>,
    pub struct_attr_patches: Vec<StructAttrPatch>,
}

impl<'a> PostProcessOptions<'a> {
    pub fn needs_processing(&self) -> bool {
        self.pdfa.is_3b()
            || self.pdfua
            || !self.attachments.is_empty()
            || self.encryption.is_some()
            || self.reserve_signature
            || !self.form_xobjects.is_empty()
            || !self.struct_attr_patches.is_empty()
    }
}

#[derive(Debug, Clone)]
struct PdfObj {
    /// Everything before `stream\n` (for stream objects) or the full object body.
    head: Vec<u8>,
    /// Raw stream payload (if this object is a stream).
    stream: Option<Vec<u8>>,
}

struct ParsedPdf {
    header: Vec<u8>,
    objects: BTreeMap<u32, PdfObj>,
    root_id: u32,
    info_id: Option<u32>,
    id_hex: Option<[u8; 16]>,
    next_id: u32,
}

impl ParsedPdf {
    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

/// Entry point: applies all enabled PDF post-processing passes cleanly.
#[inline(never)]
pub fn post_process_pdf(pdf_bytes: Vec<u8>, opts: &PostProcessOptions<'_>) -> Result<Vec<u8>, String> {
    if !opts.needs_processing() {
        return Ok(pdf_bytes);
    }

    if opts.pdfa.is_enabled() && opts.encryption.is_some() {
        return Err("PDF/A conformance forbids PDF encryption (/Encrypt).".to_string());
    }

    let mut doc = parse_pdf(&pdf_bytes)?;

    // 0. Rewrite tagged `/StructElem` attribute markers (`/ColSpan`, `/RowSpan`, `/Scope`, `/BBox`).
    if !opts.struct_attr_patches.is_empty() {
        apply_struct_attr_patches(&mut doc, &opts.struct_attr_patches);
    }

    // 1. Transplant shared `/Subtype /Form` XObjects (multi-page deduplication).
    if !opts.form_xobjects.is_empty() {
        transplant_form_xobjects(&mut doc, &opts.form_xobjects)?;
    }

    // 2. Embed file attachments (`/EmbeddedFiles` + `/AF`).
    let mut has_xml_attachment = false;
    let mut xml_filename: Option<String> = None;
    if !opts.attachments.is_empty() {
        for att in opts.attachments {
            if att.mime_type.to_ascii_lowercase().contains("xml")
                || att.name.to_ascii_lowercase().ends_with(".xml")
            {
                has_xml_attachment = true;
                if xml_filename.is_none() {
                    xml_filename = Some(att.name.clone());
                }
            }
        }
        embed_attachments(&mut doc, opts.attachments)?;
    }

    // 3. Patch or synthesize XMP metadata & PDF/A-3b / PDF/UA-1 catalog & page entries.
    if opts.pdfa.is_3b() || opts.pdfua {
        apply_pdfa3_and_pdfua(
            &mut doc,
            opts.pdfa,
            opts.pdfua,
            opts.title,
            opts.creator,
            has_xml_attachment,
            xml_filename.as_deref(),
        )?;
    }

    // 4. Optional AES-256 R=6 encryption (ISO 32000-2).
    let mut encrypt_id: Option<u32> = None;
    let mut file_key_opt: Option<[u8; 32]> = None;
    if let Some(enc) = opts.encryption {
        let (eid, fkey) = apply_aes256_r6_encryption(&mut doc, enc, &pdf_bytes)?;
        encrypt_id = Some(eid);
        file_key_opt = Some(fkey);
    }

    // 5. Serialize base (or encrypted) PDF.
    let (mut out, prev_xref_offset) = serialize_pdf(&doc, encrypt_id);

    // 6. Optional PAdES `/ByteRange` digital signature placeholder (appended as incremental update).
    if opts.reserve_signature {
        out = append_signature_reservation(
            out,
            &doc,
            prev_xref_offset,
            encrypt_id,
            file_key_opt.as_ref(),
            opts.signature_contents_bytes.max(1024),
        )?;
    }

    Ok(out)
}

// ---------------------------------------------------------------------------
// Minimal PDF 1.4–2.0 Parser (tailored for Skia's classic xref table output)
// ---------------------------------------------------------------------------

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn rfind_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

fn parse_pdf(bytes: &[u8]) -> Result<ParsedPdf, String> {
    if !bytes.starts_with(b"%PDF-") {
        return Err("Invalid PDF header.".to_string());
    }

    // Preserve first 2 lines (header + binary comment) up to first object.
    let mut header_end = 0usize;
    let mut newlines = 0usize;
    for (i, &b) in bytes.iter().enumerate().take(64) {
        if b == b'\n' {
            newlines += 1;
            header_end = i + 1;
            if newlines >= 2 {
                break;
            }
        }
    }
    if header_end == 0 {
        header_end = 9.min(bytes.len());
    }
    let header = bytes[..header_end].to_vec();

    let startxref_pos = rfind_subslice(bytes, b"startxref")
        .ok_or_else(|| "Missing startxref in PDF".to_string())?;
    let after_sxref = &bytes[startxref_pos + 9..];
    let xref_offset = parse_first_usize(after_sxref)
        .ok_or_else(|| "Invalid startxref offset in PDF".to_string())?;
    if xref_offset >= bytes.len() || !bytes[xref_offset..].starts_with(b"xref") {
        return Err("Unsupported or invalid xref table in PDF".to_string());
    }

    let trailer_rel = find_subslice(&bytes[xref_offset..], b"trailer")
        .ok_or_else(|| "Missing trailer in PDF".to_string())?;
    let trailer_pos = xref_offset + trailer_rel;
    let xref_slice = &bytes[xref_offset + 4..trailer_pos];
    let trailer_slice = &bytes[trailer_pos + 7..startxref_pos];

    let offsets = parse_xref_table(xref_slice)?;
    let root_id = extract_indirect_ref(trailer_slice, b"/Root")
        .ok_or_else(|| "Missing /Root in PDF trailer".to_string())?;
    let info_id = extract_indirect_ref(trailer_slice, b"/Info");
    let id_hex = extract_trailer_id(trailer_slice);
    let size = extract_int_value(trailer_slice, b"/Size").unwrap_or(0) as u32;

    let mut objects = BTreeMap::new();
    let mut max_id = size.saturating_sub(1);
    for (id, off) in offsets {
        if id == 0 || off >= bytes.len() {
            continue;
        }
        if id > max_id {
            max_id = id;
        }
        if let Some(obj) = parse_indirect_object(bytes, off) {
            objects.insert(id, obj);
        }
    }

    let next_id = (max_id + 1).max(size);

    Ok(ParsedPdf {
        header,
        objects,
        root_id,
        info_id,
        id_hex,
        next_id,
    })
}

fn parse_first_usize(slice: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < slice.len() && !slice[i].is_ascii_digit() {
        i += 1;
    }
    let start = i;
    while i < slice.len() && slice[i].is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return None;
    }
    std::str::from_utf8(&slice[start..i]).ok()?.parse().ok()
}

fn parse_xref_table(xref_bytes: &[u8]) -> Result<BTreeMap<u32, usize>, String> {
    let text = String::from_utf8_lossy(xref_bytes);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let mut map = BTreeMap::new();
    while let Some(header_line) = lines.next() {
        let mut parts = header_line.split_ascii_whitespace();
        let start_id: u32 = parts
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| "Invalid xref subsection header".to_string())?;
        let count: u32 = parts
            .next()
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| "Invalid xref subsection count".to_string())?;
        for idx in 0..count {
            let entry = lines
                .next()
                .ok_or_else(|| "Truncated xref table".to_string())?;
            let mut ep = entry.split_ascii_whitespace();
            let off: usize = ep
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let _gen = ep.next();
            let kind = ep.next().unwrap_or("f");
            if kind == "n" {
                map.insert(start_id + idx, off);
            }
        }
    }
    Ok(map)
}

fn parse_indirect_object(bytes: &[u8], offset: usize) -> Option<PdfObj> {
    let slice = &bytes[offset..];
    // Find `obj` token
    let obj_kw = find_subslice(slice, b"obj")?;
    let mut body_start = obj_kw + 3;
    while body_start < slice.len() && matches!(slice[body_start], b' ' | b'\r' | b'\n' | b'\t') {
        body_start += 1;
    }

    // Check if this object is a stream by scanning for `endobj` and `stream`.
    // Important: for stream objects, read `/Length` if literal to jump cleanly over binary payload!
    let mut scan_end = slice.len();
    // Look ahead in the header (up to 4096 bytes) for `>>` followed by `stream`
    let header_probe = &slice[body_start..slice.len().min(body_start + 8192)];
    if let Some((stream_kw_rel, dict_end_rel)) = find_stream_keyword(header_probe) {
        let head = slice[body_start..body_start + dict_end_rel].to_vec();
        let mut stream_start = body_start + stream_kw_rel + 6;
        if stream_start < slice.len() && slice[stream_start] == b'\r' {
            stream_start += 1;
        }
        if stream_start < slice.len() && slice[stream_start] == b'\n' {
            stream_start += 1;
        }
        // Prefer exact `/Length N` if present in `head`
        let stream_data = if let Some(len) = extract_int_value(&head, b"/Length") {
            let len = len.max(0) as usize;
            let end = (stream_start + len).min(slice.len());
            slice[stream_start..end].to_vec()
        } else {
            let end_rel = find_subslice(&slice[stream_start..], b"endstream")?;
            let mut end = stream_start + end_rel;
            if end > stream_start && slice[end - 1] == b'\n' {
                end -= 1;
                if end > stream_start && slice[end - 1] == b'\r' {
                    end -= 1;
                }
            }
            slice[stream_start..end].to_vec()
        };
        return Some(PdfObj {
            head,
            stream: Some(stream_data),
        });
    }

    if let Some(endobj_rel) = find_subslice(&slice[body_start..], b"endobj") {
        scan_end = body_start + endobj_rel;
    }
    let mut head = slice[body_start..scan_end].to_vec();
    while head.last().is_some_and(|b| b.is_ascii_whitespace()) {
        head.pop();
    }
    Some(PdfObj { head, stream: None })
}

/// Finds `stream` keyword immediately following the top-level object dictionary `>>`,
/// returning `(stream_kw_offset, dict_end_offset)` relative to `probe`.
fn find_stream_keyword(probe: &[u8]) -> Option<(usize, usize)> {
    // Only objects starting with `<<` can be streams.
    if !probe.starts_with(b"<<") {
        return None;
    }
    let mut depth = 0i32;
    let mut i = 0usize;
    let len = probe.len();
    while i < len {
        match probe[i] {
            b'(' => {
                // Skip literal string
                i += 1;
                let mut pdepth = 1i32;
                while i < len && pdepth > 0 {
                    if probe[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if probe[i] == b'(' {
                        pdepth += 1;
                    } else if probe[i] == b')' {
                        pdepth -= 1;
                    }
                    i += 1;
                }
            }
            b'<' if i + 1 < len && probe[i + 1] == b'<' => {
                depth += 1;
                i += 2;
            }
            b'>' if i + 1 < len && probe[i + 1] == b'>' => {
                depth -= 1;
                i += 2;
                if depth == 0 {
                    let dict_end = i;
                    let mut j = dict_end;
                    while j < len && probe[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if probe[j..].starts_with(b"stream")
                        && probe
                            .get(j + 6)
                            .is_some_and(|&c| c == b'\n' || c == b'\r')
                    {
                        return Some((j, dict_end));
                    }
                    return None;
                }
            }
            _ => i += 1,
        }
    }
    None
}

fn extract_indirect_ref(dict: &[u8], key: &[u8]) -> Option<u32> {
    let mut pos = 0;
    while let Some(rel) = find_subslice(&dict[pos..], key) {
        let idx = pos + rel + key.len();
        // Ensure key boundary (next byte must be whitespace, `<`, `[`, `/`, or EOF)
        if idx < dict.len()
            && !dict[idx].is_ascii_whitespace()
            && !matches!(dict[idx], b'<' | b'[' | b'/')
        {
            pos = idx;
            continue;
        }
        let rest = &dict[idx..];
        let mut i = 0;
        while i < rest.len() && rest[i].is_ascii_whitespace() {
            i += 1;
        }
        let num_start = i;
        while i < rest.len() && rest[i].is_ascii_digit() {
            i += 1;
        }
        if i == num_start {
            pos = idx;
            continue;
        }
        let num: u32 = std::str::from_utf8(&rest[num_start..i]).ok()?.parse().ok()?;
        while i < rest.len() && rest[i].is_ascii_whitespace() {
            i += 1;
        }
        if rest[i..].starts_with(b"0 R") || rest[i..].starts_with(b"0\nR") {
            return Some(num);
        }
        pos = idx;
    }
    None
}

fn extract_int_value(dict: &[u8], key: &[u8]) -> Option<i64> {
    let mut pos = 0;
    while let Some(rel) = find_subslice(&dict[pos..], key) {
        let idx = pos + rel + key.len();
        if idx < dict.len() && !dict[idx].is_ascii_whitespace() {
            pos = idx;
            continue;
        }
        let rest = &dict[idx..];
        let mut i = 0;
        while i < rest.len() && rest[i].is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        if i < rest.len() && (rest[i] == b'-' || rest[i] == b'+') {
            i += 1;
        }
        let dig_start = i;
        while i < rest.len() && rest[i].is_ascii_digit() {
            i += 1;
        }
        if i > dig_start {
            // Make sure it's not an indirect ref like `12 0 R`
            let mut j = i;
            while j < rest.len() && rest[j].is_ascii_whitespace() {
                j += 1;
            }
            if !rest[j..].starts_with(b"0 R") {
                return std::str::from_utf8(&rest[start..i]).ok()?.parse().ok();
            }
        }
        pos = idx;
    }
    None
}

fn extract_trailer_id(trailer: &[u8]) -> Option<[u8; 16]> {
    let idx = find_subslice(trailer, b"/ID")?;
    let rest = &trailer[idx + 3..];
    // Skia writes the ID as a literal string when that is shorter than hex.
    let start = rest.iter().position(|&b| b == b'<' || b == b'(')?;
    let decoded = if rest[start] == b'(' {
        parse_pdf_literal_string(rest, start).0
    } else {
        let gt = rest[start + 1..].iter().position(|&b| b == b'>')?;
        decode_hex(std::str::from_utf8(&rest[start + 1..start + 1 + gt]).ok()?)?
    };
    if decoded.len() == 16 {
        let mut out = [0u8; 16];
        out.copy_from_slice(&decoded);
        Some(out)
    } else {
        None
    }
}

/// Inserts or replaces a top-level dictionary entry in `dict` (which must start with `<<` and end with `>>`).
fn dict_set_entry(dict: &[u8], key: &[u8], value: &[u8]) -> Vec<u8> {
    let cleaned = dict_remove_entry(dict, key);
    if cleaned.len() >= 2 && cleaned.ends_with(b">>") {
        let mut out = Vec::with_capacity(cleaned.len() + key.len() + value.len() + 4);
        out.extend_from_slice(&cleaned[..cleaned.len() - 2]);
        if !out.ends_with(b"\n") && !out.ends_with(b" ") {
            out.push(b'\n');
        }
        out.extend_from_slice(key);
        out.push(b' ');
        out.extend_from_slice(value);
        out.extend_from_slice(b">>");
        out
    } else {
        cleaned
    }
}

/// Removes a top-level dictionary entry `key <value>` from `dict` if present.
fn dict_remove_entry(dict: &[u8], key: &[u8]) -> Vec<u8> {
    if !dict.starts_with(b"<<") {
        return dict.to_vec();
    }
    let Some((start, end)) = find_top_level_dict_entry(dict, key) else {
        return dict.to_vec();
    };
    let mut out = Vec::with_capacity(dict.len());
    out.extend_from_slice(&dict[..start]);
    out.extend_from_slice(&dict[end..]);
    out
}

/// Returns `(entry_start, entry_end)` of a top-level `key <value>` inside a `<< ... >>` dict.
fn find_top_level_dict_entry(dict: &[u8], key: &[u8]) -> Option<(usize, usize)> {
    let len = dict.len();
    if len < 4 || !dict.starts_with(b"<<") {
        return None;
    }
    let mut i = 2usize;
    while i + 1 < len {
        while i < len && dict[i].is_ascii_whitespace() {
            i += 1;
        }
        if i + 1 >= len || (dict[i] == b'>' && dict[i + 1] == b'>') {
            break;
        }
        if dict[i] != b'/' {
            i += 1;
            continue;
        }
        let k_start = i;
        i += 1;
        while i < len && !is_pdf_delim_or_ws(dict[i]) {
            i += 1;
        }
        let k_end = i;
        let val_end = skip_pdf_value(dict, k_end);
        if &dict[k_start..k_end] == key {
            return Some((k_start, val_end));
        }
        i = val_end;
    }
    None
}

/// Extracts the raw slice of a top-level dictionary value for `key`.
fn dict_get_value<'a>(dict: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    let (k_start, val_end) = find_top_level_dict_entry(dict, key)?;
    let mut v_start = k_start + key.len();
    while v_start < val_end && dict[v_start].is_ascii_whitespace() {
        v_start += 1;
    }
    Some(&dict[v_start..val_end])
}

#[inline]
fn is_pdf_delim_or_ws(b: u8) -> bool {
    b.is_ascii_whitespace()
        || matches!(
            b,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
        )
}

fn skip_pdf_value(bytes: &[u8], mut i: usize) -> usize {
    let len = bytes.len();
    while i < len && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= len {
        return i;
    }
    match bytes[i] {
        b'<' if i + 1 < len && bytes[i + 1] == b'<' => {
            // Nested dictionary
            let mut depth = 0i32;
            while i < len {
                if bytes[i] == b'(' {
                    i = skip_pdf_value(bytes, i);
                } else if bytes[i] == b'<' && i + 1 < len && bytes[i + 1] == b'<' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'>' && i + 1 < len && bytes[i + 1] == b'>' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        return i;
                    }
                } else {
                    i += 1;
                }
            }
            len
        }
        b'<' => {
            i += 1;
            while i < len && bytes[i] != b'>' {
                i += 1;
            }
            (i + 1).min(len)
        }
        b'(' => {
            i += 1;
            let mut depth = 1i32;
            while i < len && depth > 0 {
                if bytes[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if bytes[i] == b'(' {
                    depth += 1;
                } else if bytes[i] == b')' {
                    depth -= 1;
                }
                i += 1;
            }
            i.min(len)
        }
        b'[' => {
            i += 1;
            let mut depth = 1i32;
            while i < len && depth > 0 {
                if bytes[i] == b'(' {
                    i = skip_pdf_value(bytes, i);
                    continue;
                }
                if bytes[i] == b'[' {
                    depth += 1;
                } else if bytes[i] == b']' {
                    depth -= 1;
                }
                i += 1;
            }
            i.min(len)
        }
        b'/' => {
            i += 1;
            while i < len && !is_pdf_delim_or_ws(bytes[i]) {
                i += 1;
            }
            i
        }
        _ => {
            // Number (possibly followed by `0 R`), boolean, null
            let start = i;
            while i < len && !is_pdf_delim_or_ws(bytes[i]) {
                i += 1;
            }
            // Check for indirect reference `N G R`
            let tok = &bytes[start..i];
            if !tok.is_empty() && tok.iter().all(|b| b.is_ascii_digit()) {
                let mut j = i;
                while j < len && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                let g_start = j;
                while j < len && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > g_start {
                    while j < len && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < len && bytes[j] == b'R' && (j + 1 >= len || is_pdf_delim_or_ws(bytes[j + 1])) {
                        return j + 1;
                    }
                }
            }
            i
        }
    }
}

/// Collects all `/Type /Page` object IDs in page tree order (depth-first via `/Pages /Kids`).
fn collect_page_ids(doc: &ParsedPdf) -> Vec<u32> {
    let mut out = Vec::new();
    let Some(cat) = doc.objects.get(&doc.root_id) else {
        return out;
    };
    let Some(pages_id) = extract_indirect_ref(&cat.head, b"/Pages") else {
        return out;
    };
    fn walk(doc: &ParsedPdf, node_id: u32, out: &mut Vec<u32>, depth: usize) {
        if depth > 64 {
            return;
        }
        let Some(obj) = doc.objects.get(&node_id) else {
            return;
        };
        if let Some(kids) = dict_get_value(&obj.head, b"/Kids") {
            for kid_id in extract_all_indirect_refs(kids) {
                walk(doc, kid_id, out, depth + 1);
            }
        } else if find_subslice(&obj.head, b"/Page").is_some() {
            out.push(node_id);
        }
    }
    walk(doc, pages_id, &mut out, 0);
    out
}

fn extract_all_indirect_refs(slice: &[u8]) -> Vec<u32> {
    let mut refs = Vec::new();
    let mut i = 0;
    let len = slice.len();
    while i < len {
        if slice[i] == b'(' {
            i = skip_pdf_value(slice, i);
            continue;
        }
        if slice[i].is_ascii_digit() && (i == 0 || is_pdf_delim_or_ws(slice[i - 1])) {
            let start = i;
            while i < len && slice[i].is_ascii_digit() {
                i += 1;
            }
            let num_end = i;
            let mut j = i;
            while j < len && slice[j].is_ascii_whitespace() {
                j += 1;
            }
            if slice[j..].starts_with(b"0") {
                let mut k = j + 1;
                while k < len && slice[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k < len && slice[k] == b'R' && (k + 1 >= len || is_pdf_delim_or_ws(slice[k + 1]))
                {
                    if let Ok(s) = std::str::from_utf8(&slice[start..num_end]) {
                        if let Ok(id) = s.parse::<u32>() {
                            refs.push(id);
                        }
                    }
                    i = k + 1;
                    continue;
                }
            }
            continue;
        }
        i += 1;
    }
    refs
}

fn remap_indirect_refs(slice: &[u8], remap: &HashMap<u32, u32>) -> Vec<u8> {
    let mut out = Vec::with_capacity(slice.len() + 32);
    let mut i = 0;
    let len = slice.len();
    while i < len {
        if slice[i] == b'(' {
            let end = skip_pdf_value(slice, i);
            out.extend_from_slice(&slice[i..end]);
            i = end;
            continue;
        }
        if slice[i].is_ascii_digit() && (i == 0 || is_pdf_delim_or_ws(slice[i - 1])) {
            let start = i;
            while i < len && slice[i].is_ascii_digit() {
                i += 1;
            }
            let num_end = i;
            let mut j = i;
            while j < len && slice[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < len && slice[j] == b'0' {
                let mut k = j + 1;
                while k < len && slice[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k < len && slice[k] == b'R' && (k + 1 >= len || is_pdf_delim_or_ws(slice[k + 1]))
                {
                    if let Ok(s) = std::str::from_utf8(&slice[start..num_end]) {
                        if let Ok(old_id) = s.parse::<u32>() {
                            if let Some(&new_id) = remap.get(&old_id) {
                                let _ = write!(out, "{new_id} 0 R");
                                i = k + 1;
                                continue;
                            }
                        }
                    }
                }
            }
            out.extend_from_slice(&slice[start..num_end]);
            continue;
        }
        out.push(slice[i]);
        i += 1;
    }
    out
}

// ---------------------------------------------------------------------------
// 0. Tagged `/StructElem` Attribute Patching (`/ColSpan`, `/RowSpan`, `/Scope`, `/BBox`)
// ---------------------------------------------------------------------------

fn apply_struct_attr_patches(doc: &mut ParsedPdf, patches: &[StructAttrPatch]) {
    let mut by_marker: HashMap<Vec<u8>, &StructAttrPatch> = HashMap::with_capacity(patches.len());
    for p in patches {
        by_marker.insert(format!("/{}", p.marker).into_bytes(), p);
    }
    let ids: Vec<u32> = doc.objects.keys().copied().collect();
    let mut link_contents: Vec<(u32, &str)> = Vec::new();
    for oid in ids {
        let Some(obj) = doc.objects.get(&oid) else {
            continue;
        };
        if obj.stream.is_some() || find_subslice(&obj.head, b"/StructElem").is_none() {
            continue;
        }
        let Some(s_val) = dict_get_value(&obj.head, b"/S") else {
            continue;
        };
        let Some(&patch) = by_marker.get(s_val) else {
            continue;
        };
        if let (Some(text), Some(kids)) = (&patch.link_contents, dict_get_value(&obj.head, b"/K")) {
            // Annotations are referenced from `<</Type /OBJR /Obj n 0 R>>` kids.
            for id in extract_all_indirect_refs(kids) {
                link_contents.push((id, text));
            }
        }
        let mut head = dict_set_entry(
            &obj.head,
            b"/S",
            format!("/{}", patch.real_type).as_bytes(),
        );
        let mut attrs: Vec<String> = Vec::new();
        if patch.col_span.is_some() || patch.row_span.is_some() || patch.scope.is_some() {
            let mut tbl = String::from("<</O /Table");
            if let Some(cs) = patch.col_span {
                tbl.push_str(&format!(" /ColSpan {cs}"));
            }
            if let Some(rs) = patch.row_span {
                tbl.push_str(&format!(" /RowSpan {rs}"));
            }
            match patch.scope {
                Some(HeaderScope::Column) => tbl.push_str(" /Scope /Column"),
                Some(HeaderScope::Row) => tbl.push_str(" /Scope /Row"),
                None => {}
            }
            tbl.push_str(">>");
            attrs.push(tbl);
        }
        if let Some([x1, y1, x2, y2]) = patch.bbox {
            attrs.push(format!(
                "<</O /Layout /BBox [{x1:.2} {y1:.2} {x2:.2} {y2:.2}]>>"
            ));
        }
        if !attrs.is_empty() {
            let a_val = if attrs.len() == 1 {
                attrs.into_iter().next().unwrap()
            } else {
                format!("[{}]", attrs.join(" "))
            };
            head = dict_set_entry(&head, b"/A", a_val.as_bytes());
        }
        if let Some(obj_mut) = doc.objects.get_mut(&oid) {
            obj_mut.head = head;
        }
    }
    for (id, text) in link_contents {
        if let Some(annot) = doc.objects.get_mut(&id) {
            if dict_get_value(&annot.head, b"/Subtype") == Some(b"/Link".as_slice())
                && dict_get_value(&annot.head, b"/Contents").is_none()
            {
                annot.head = dict_set_entry(&annot.head, b"/Contents", pdf_text_string(text).as_bytes());
            }
        }
    }
}

/// PDF text string: a literal for printable ASCII, UTF-16BE with a byte order mark otherwise.
fn pdf_text_string(text: &str) -> String {
    if text.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        return format!("({})", pdf_literal_escape(text));
    }
    let mut hex = String::from("<FEFF");
    for unit in text.encode_utf16() {
        hex.push_str(&format!("{unit:04X}"));
    }
    hex.push('>');
    hex
}

// ---------------------------------------------------------------------------
// 1. True `/Subtype /Form` XObject Transplanting
// ---------------------------------------------------------------------------

#[inline(never)]
fn transplant_form_xobjects(
    doc: &mut ParsedPdf,
    specs: &[FormXObjectSpec],
) -> Result<(), String> {
    let page_ids = collect_page_ids(doc);
    if page_ids.is_empty() {
        return Ok(());
    }

    // Placements grouped by target page, so each page's `/Contents` is rewritten exactly once.
    let mut by_page: BTreeMap<u32, Vec<ResolvedPlacement>> = BTreeMap::new();

    for (spec_idx, spec) in specs.iter().enumerate() {
        if spec.placements.is_empty() || spec.sub_pdf.is_empty() {
            continue;
        }
        let sub = parse_pdf(&spec.sub_pdf)?;
        let sub_pages = collect_page_ids(&sub);
        let Some(&sub_page_id) = sub_pages.first() else {
            continue;
        };
        let Some(sub_page) = sub.objects.get(&sub_page_id) else {
            continue;
        };
        let Some(contents_id) = extract_indirect_ref(&sub_page.head, b"/Contents") else {
            continue;
        };
        let Some(contents_obj) = sub.objects.get(&contents_id) else {
            continue;
        };
        let Some(content_stream) = &contents_obj.stream else {
            continue;
        };

        // Extract `/Resources` dictionary from sub-page (inline or indirect).
        let resources_bytes: Vec<u8> = match dict_get_value(&sub_page.head, b"/Resources") {
            Some(val) if val.starts_with(b"<<") => val.to_vec(),
            Some(val) => {
                if let Some(rid) = extract_all_indirect_refs(val).first().copied() {
                    sub.objects
                        .get(&rid)
                        .map(|o| o.head.clone())
                        .unwrap_or_else(|| b"<<>>".to_vec())
                } else {
                    b"<<>>".to_vec()
                }
            }
            None => b"<<>>".to_vec(),
        };

        // Transitively collect all resource objects referenced by `/Resources`.
        let mut needed: BTreeSet<u32> = BTreeSet::new();
        let mut queue: Vec<u32> = extract_all_indirect_refs(&resources_bytes);
        while let Some(oid) = queue.pop() {
            if !needed.insert(oid) {
                continue;
            }
            if let Some(obj) = sub.objects.get(&oid) {
                for child_ref in extract_all_indirect_refs(&obj.head) {
                    if !needed.contains(&child_ref) {
                        queue.push(child_ref);
                    }
                }
            }
        }

        // Allocate fresh IDs in main doc and copy remapped resource objects.
        let mut remap: HashMap<u32, u32> = HashMap::with_capacity(needed.len());
        for &old_id in &needed {
            remap.insert(old_id, doc.alloc_id());
        }
        for &old_id in &needed {
            if let Some(obj) = sub.objects.get(&old_id) {
                let new_id = remap[&old_id];
                let remapped_head = remap_indirect_refs(&obj.head, &remap);
                doc.objects.insert(
                    new_id,
                    PdfObj {
                        head: remapped_head,
                        stream: obj.stream.clone(),
                    },
                );
            }
        }

        // Build the single shared `/Subtype /Form` XObject!
        let remapped_resources = remap_indirect_refs(&resources_bytes, &remap);
        let has_flate = find_subslice(&contents_obj.head, b"/FlateDecode").is_some();
        let mut form_head = Vec::with_capacity(remapped_resources.len() + 160);
        let _ = write!(
            form_head,
            "<</Type /XObject\n/Subtype /Form\n/FormType 1\n/BBox [0 0 {:.3} {:.3}]\n/Resources ",
            spec.width_pt, spec.height_pt
        );
        form_head.extend_from_slice(&remapped_resources);
        if has_flate {
            form_head.extend_from_slice(b"\n/Filter /FlateDecode");
        }
        let _ = write!(form_head, "\n/Length {}>>", content_stream.len());

        let form_obj_id = doc.alloc_id();
        doc.objects.insert(
            form_obj_id,
            PdfObj {
                head: form_head,
                stream: Some(content_stream.clone()),
            },
        );

        let form_name = format!("/Fm{spec_idx}");

        for pl in &spec.placements {
            let Some(&page_id) = page_ids.get(pl.emitted_page_idx) else {
                continue;
            };
            let page_top = doc
                .objects
                .get(&page_id)
                .and_then(|page| page_top_pt(&page.head))
                .ok_or_else(|| "Missing /MediaBox on PDF page".to_string())?;
            by_page.entry(page_id).or_default().push(ResolvedPlacement {
                form_name: form_name.clone(),
                form_obj_id,
                tx_pt: pl.left_pt,
                ty_pt: page_top - pl.top_pt - spec.height_pt,
                is_artifact: spec.is_artifact,
            });
        }
    }

    // Skia opens every page's content with an unrestored `s 0 0 -s 0 H cm`, and a page's
    // `/Contents` streams run as one. Wrap the page's own content in `q ... Q` so the forms are
    // placed in the untouched page space. The `q` stream is identical, so all pages share it.
    let mut save_stream_id: Option<u32> = None;
    for (page_id, placements) in by_page {
        let Some(mut page_head) = doc.objects.get(&page_id).map(|o| o.head.clone()) else {
            continue;
        };
        let existing_contents: Option<Vec<u8>> =
            dict_get_value(&page_head, b"/Contents").map(|existing| {
                existing
                    .strip_prefix(b"[")
                    .and_then(|v| v.strip_suffix(b"]"))
                    .unwrap_or(existing)
                    .to_vec()
            });

        let mut overlay: Vec<u8> = Vec::with_capacity(96 * placements.len() + 2);
        if existing_contents.is_some() {
            overlay.extend_from_slice(b"Q\n");
        }
        for pl in &placements {
            if pl.is_artifact {
                overlay.extend_from_slice(b"/Artifact <</Type /Pagination>> BDC\n");
            }
            let _ = write!(
                overlay,
                "q 1 0 0 1 {:.3} {:.3} cm {} Do Q\n",
                pl.tx_pt, pl.ty_pt, pl.form_name
            );
            if pl.is_artifact {
                overlay.extend_from_slice(b"EMC\n");
            }
        }
        let overlay_id = insert_plain_stream(doc, overlay);

        let new_contents = match existing_contents {
            Some(existing) => {
                let save_id =
                    *save_stream_id.get_or_insert_with(|| insert_plain_stream(doc, b"q\n".to_vec()));
                let mut v = format!("[{save_id} 0 R ").into_bytes();
                v.extend_from_slice(&existing);
                let _ = write!(v, " {overlay_id} 0 R]");
                v
            }
            None => format!("{overlay_id} 0 R").into_bytes(),
        };
        page_head = dict_set_entry(&page_head, b"/Contents", &new_contents);

        // Register every placed form in the page's `/Resources << /XObject << ... >> >>`.
        for pl in &placements {
            let xobj_entry = format!("{} {} 0 R", pl.form_name, pl.form_obj_id);
            match dict_get_value(&page_head, b"/Resources") {
                Some(res_val) if res_val.starts_with(b"<<") => {
                    let new_res = add_xobject_to_resources_dict(res_val, &xobj_entry);
                    page_head = dict_set_entry(&page_head, b"/Resources", &new_res);
                }
                Some(res_val) => {
                    if let Some(res_id) = extract_all_indirect_refs(res_val).first().copied() {
                        if let Some(res_obj) = doc.objects.get_mut(&res_id) {
                            res_obj.head = add_xobject_to_resources_dict(&res_obj.head, &xobj_entry);
                        }
                    }
                }
                None => {
                    let new_res = format!("<</XObject <<{xobj_entry}>>>>").into_bytes();
                    page_head = dict_set_entry(&page_head, b"/Resources", &new_res);
                }
            }
        }

        if let Some(page_obj) = doc.objects.get_mut(&page_id) {
            page_obj.head = page_head;
        }
    }

    Ok(())
}

/// A `FormPlacement` resolved to its form object and PDF user-space translation.
struct ResolvedPlacement {
    form_name: String,
    form_obj_id: u32,
    tx_pt: f32,
    ty_pt: f32,
    is_artifact: bool,
}

/// Top edge (`y2`) of a page's `/MediaBox [x1 y1 x2 y2]`.
fn page_top_pt(page_head: &[u8]) -> Option<f32> {
    let media_box = dict_get_value(page_head, b"/MediaBox")?;
    let inner = media_box.strip_prefix(b"[")?.strip_suffix(b"]")?;
    std::str::from_utf8(inner)
        .ok()?
        .split_ascii_whitespace()
        .nth(3)?
        .parse()
        .ok()
}

/// Adds an uncompressed content stream object and returns its ID.
fn insert_plain_stream(doc: &mut ParsedPdf, data: Vec<u8>) -> u32 {
    let id = doc.alloc_id();
    doc.objects.insert(
        id,
        PdfObj {
            head: format!("<</Length {}>>", data.len()).into_bytes(),
            stream: Some(data),
        },
    );
    id
}

fn add_xobject_to_resources_dict(res_dict: &[u8], xobj_entry: &str) -> Vec<u8> {
    if let Some(existing_xobj) = dict_get_value(res_dict, b"/XObject") {
        if existing_xobj.starts_with(b"<<") && existing_xobj.ends_with(b">>") {
            let mut merged = Vec::with_capacity(existing_xobj.len() + xobj_entry.len() + 4);
            merged.extend_from_slice(&existing_xobj[..existing_xobj.len() - 2]);
            merged.push(b'\n');
            merged.extend_from_slice(xobj_entry.as_bytes());
            merged.extend_from_slice(b">>");
            return dict_set_entry(res_dict, b"/XObject", &merged);
        }
    }
    let val = format!("<<{xobj_entry}>>").into_bytes();
    dict_set_entry(res_dict, b"/XObject", &val)
}

// ---------------------------------------------------------------------------
// 2. Embedded File Attachments (`/EmbeddedFiles` + `/AF`)
// ---------------------------------------------------------------------------

#[inline(never)]
fn embed_attachments(
    doc: &mut ParsedPdf,
    attachments: &[PdfAttachmentInput],
) -> Result<(), String> {
    let mut entries: Vec<(String, u32)> = Vec::with_capacity(attachments.len());
    let mut af_refs = Vec::new();

    for att in attachments {
        let raw_bytes = base64::engine::general_purpose::STANDARD
            .decode(att.base64.trim())
            .map_err(|e| format!("Invalid base64 in attachment '{}': {e}", att.name))?;

        let compressed = zlib_wrap_stored(&raw_bytes);

        let mime_escaped = pdf_name_escape(&att.mime_type);
        let ef_head = format!(
            "<</Type /EmbeddedFile\n/Subtype /{mime_escaped}\n/Filter /FlateDecode\n/Length {}\n/Params <</Size {}>>>>",
            compressed.len(),
            raw_bytes.len()
        )
        .into_bytes();
        let ef_id = doc.alloc_id();
        doc.objects.insert(
            ef_id,
            PdfObj {
                head: ef_head,
                stream: Some(compressed),
            },
        );

        let name_esc = pdf_literal_escape(&att.name);
        let rel = normalize_af_relationship(&att.relationship);
        let mut fs_head = format!(
            "<</Type /Filespec\n/F ({name_esc})\n/UF ({name_esc})\n/EF <</F {ef_id} 0 R /UF {ef_id} 0 R>>\n/AFRelationship /{rel}"
        );
        if let Some(desc) = att.description.as_deref().filter(|s| !s.is_empty()) {
            let desc_esc = pdf_literal_escape(desc);
            fs_head.push_str(&format!("\n/Desc ({desc_esc})"));
        }
        fs_head.push_str(">>");

        let fs_id = doc.alloc_id();
        doc.objects.insert(
            fs_id,
            PdfObj {
                head: fs_head.into_bytes(),
                stream: None,
            },
        );

        entries.push((att.name.clone(), fs_id));
        af_refs.push(format!("{fs_id} 0 R"));
    }

    // Name tree `/Names` entries MUST be sorted lexicographically by key.
    entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut names_arr = String::from("[");
    for (idx, (name, fs_id)) in entries.iter().enumerate() {
        if idx > 0 {
            names_arr.push(' ');
        }
        names_arr.push('(');
        names_arr.push_str(&pdf_literal_escape(name));
        names_arr.push_str(&format!(") {fs_id} 0 R"));
    }
    names_arr.push(']');

    let ef_tree_id = doc.alloc_id();
    doc.objects.insert(
        ef_tree_id,
        PdfObj {
            head: format!("<</Names {names_arr}>>").into_bytes(),
            stream: None,
        },
    );

    let names_dict_id = doc.alloc_id();
    doc.objects.insert(
        names_dict_id,
        PdfObj {
            head: format!("<</EmbeddedFiles {ef_tree_id} 0 R>>").into_bytes(),
            stream: None,
        },
    );

    let af_arr = format!("[{}]", af_refs.join(" "));
    if let Some(cat) = doc.objects.get_mut(&doc.root_id) {
        cat.head = dict_set_entry(&cat.head, b"/Names", format!("{names_dict_id} 0 R").as_bytes());
        cat.head = dict_set_entry(&cat.head, b"/AF", af_arr.as_bytes());
    }

    Ok(())
}

fn normalize_af_relationship(rel: &str) -> &'static str {
    match rel.trim() {
        "Data" | "data" => "Data",
        "Source" | "source" => "Source",
        "Supplement" | "supplement" => "Supplement",
        "Unspecified" | "unspecified" => "Unspecified",
        _ => "Alternative",
    }
}

/// Wraps raw bytes in a valid RFC 1950 zlib / RFC 1951 stored-block stream so
/// `/Filter /FlateDecode` works in every PDF reader without linking a DEFLATE encoder.
fn zlib_wrap_stored(data: &[u8]) -> Vec<u8> {
    const MAX_BLOCK: usize = 65_535;
    let num_blocks = data.len().div_ceil(MAX_BLOCK).max(1);
    let mut out = Vec::with_capacity(2 + data.len() + num_blocks * 5 + 4);
    out.push(0x78); // CMF: deflate, 32K window
    out.push(0x01); // FLG: fastest, FCHECK valid ((0x7801 % 31) == 0)

    if data.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
    } else {
        let mut offset = 0;
        while offset < data.len() {
            let end = (offset + MAX_BLOCK).min(data.len());
            let chunk = &data[offset..end];
            let is_final = end == data.len();
            let len = chunk.len() as u16;
            let nlen = !len;
            out.push(if is_final { 0x01 } else { 0x00 });
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&nlen.to_le_bytes());
            out.extend_from_slice(chunk);
            offset = end;
        }
    }

    // Adler-32 checksum (RFC 1950)
    const MOD_ADLER: u32 = 65_521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    let adler = (b << 16) | a;
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn pdf_name_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for b in input.bytes() {
        if b <= 0x20
            || b >= 0x7f
            || matches!(
                b,
                b'#' | b'/' | b'%' | b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}'
            )
        {
            let _ = std::fmt::Write::write_fmt(&mut out, format_args!("#{b:02X}"));
        } else {
            out.push(b as char);
        }
    }
    out
}

fn pdf_literal_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 3. PDF/A-3b & PDF/UA-1 XMP Metadata, Catalog & Page Compliance
// ---------------------------------------------------------------------------

#[inline(never)]
fn apply_pdfa3_and_pdfua(
    doc: &mut ParsedPdf,
    pdfa: PdfALevel,
    is_pdfua: bool,
    title: &str,
    creator: &str,
    has_xml_attachment: bool,
    xml_filename: Option<&str>,
) -> Result<(), String> {
    let is_pdfa3b = pdfa.is_3b();
    let safe_title = if title.trim().is_empty() {
        "Untitled Document"
    } else {
        title.trim()
    };
    let safe_creator = if creator.trim().is_empty() {
        "@pdfs/lambda-pdf"
    } else {
        creator.trim()
    };

    // Find existing `/Metadata` object or synthesize a fresh XMP packet.
    let existing_meta_id = doc
        .objects
        .get(&doc.root_id)
        .and_then(|cat| extract_indirect_ref(&cat.head, b"/Metadata"));

    let mut xmp = if let Some(mid) = existing_meta_id {
        doc.objects
            .get(&mid)
            .and_then(|o| o.stream.as_ref())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .unwrap_or_default()
    } else {
        String::new()
    };

    if xmp.is_empty() {
        let title_xml = xml_escape(safe_title);
        let creator_xml = xml_escape(safe_creator);
        xmp = format!(
            "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
<rdf:Description rdf:about=\"\"\n\
 xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n\
 xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n\
 xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\">\n\
<xmp:CreatorTool>{creator_xml}</xmp:CreatorTool>\n\
<dc:format>application/pdf</dc:format>\n\
<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{title_xml}</rdf:li></rdf:Alt></dc:title>\n\
<pdf:Producer>Skia/PDF</pdf:Producer>\n\
</rdf:Description>\n\
</rdf:RDF>\n\
</x:xmpmeta>\n\
<?xpacket end=\"w\"?>\n"
        );
    }

    // PDF/A allows properties outside its predefined XMP schemas only when the packet describes
    // them. All descriptions belong in one `pdfaExtension:schemas` bag.
    let mut extension_schemas = String::new();

    if is_pdfa3b {
        if xmp.contains("<pdfaid:part>2</pdfaid:part>") {
            xmp = xmp.replace("<pdfaid:part>2</pdfaid:part>", "<pdfaid:part>3</pdfaid:part>");
        } else if !xmp.contains("pdfaid:part") {
            let pdfa_block = "\n<rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\n\
<pdfaid:part>3</pdfaid:part>\n\
<pdfaid:conformance>B</pdfaid:conformance>\n\
</rdf:Description>\n";
            xmp = insert_before_rdf_close(xmp, pdfa_block);
        }

        if has_xml_attachment {
            let fname = xml_escape(xml_filename.unwrap_or("factur-x.xml"));
            let fx_ext = format!(
                "\n<rdf:Description rdf:about=\"\"\n\
 xmlns:fx=\"urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#\">\n\
<fx:DocumentType>INVOICE</fx:DocumentType>\n\
<fx:DocumentFileName>{fname}</fx:DocumentFileName>\n\
<fx:Version>1.0</fx:Version>\n\
<fx:ConformanceLevel>EN 16931</fx:ConformanceLevel>\n\
</rdf:Description>\n"
            );
            xmp = insert_before_rdf_close(xmp, &fx_ext);
            extension_schemas.push_str(
                "<rdf:li rdf:parseType=\"Resource\">\n\
<pdfaSchema:schema>Factur-X PDFA Extension Schema</pdfaSchema:schema>\n\
<pdfaSchema:namespaceURI>urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#</pdfaSchema:namespaceURI>\n\
<pdfaSchema:prefix>fx</pdfaSchema:prefix>\n\
<pdfaSchema:property><rdf:Seq>\n\
<rdf:li rdf:parseType=\"Resource\"><pdfaProperty:name>DocumentFileName</pdfaProperty:name><pdfaProperty:valueType>Text</pdfaProperty:valueType><pdfaProperty:category>external</pdfaProperty:category><pdfaProperty:description>The name of the embedded XML document</pdfaProperty:description></rdf:li>\n\
<rdf:li rdf:parseType=\"Resource\"><pdfaProperty:name>DocumentType</pdfaProperty:name><pdfaProperty:valueType>Text</pdfaProperty:valueType><pdfaProperty:category>external</pdfaProperty:category><pdfaProperty:description>The type of the hybrid document</pdfaProperty:description></rdf:li>\n\
<rdf:li rdf:parseType=\"Resource\"><pdfaProperty:name>Version</pdfaProperty:name><pdfaProperty:valueType>Text</pdfaProperty:valueType><pdfaProperty:category>external</pdfaProperty:category><pdfaProperty:description>The actual version of the standard</pdfaProperty:description></rdf:li>\n\
<rdf:li rdf:parseType=\"Resource\"><pdfaProperty:name>ConformanceLevel</pdfaProperty:name><pdfaProperty:valueType>Text</pdfaProperty:valueType><pdfaProperty:category>external</pdfaProperty:category><pdfaProperty:description>The conformance level of the embedded XML document</pdfaProperty:description></rdf:li>\n\
</rdf:Seq></pdfaSchema:property>\n\
</rdf:li>\n",
            );
        }
    }

    if is_pdfua {
        if !xmp.contains("pdfuaid:part") {
            let ua_block = "\n<rdf:Description rdf:about=\"\" xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\">\n\
<pdfuaid:part>1</pdfuaid:part>\n\
</rdf:Description>\n";
            xmp = insert_before_rdf_close(xmp, ua_block);
        }
        if pdfa.is_enabled() {
            extension_schemas.push_str(
                "<rdf:li rdf:parseType=\"Resource\">\n\
<pdfaSchema:schema>PDF/UA identification schema</pdfaSchema:schema>\n\
<pdfaSchema:namespaceURI>http://www.aiim.org/pdfua/ns/id/</pdfaSchema:namespaceURI>\n\
<pdfaSchema:prefix>pdfuaid</pdfaSchema:prefix>\n\
<pdfaSchema:property><rdf:Seq>\n\
<rdf:li rdf:parseType=\"Resource\"><pdfaProperty:name>part</pdfaProperty:name><pdfaProperty:valueType>Integer</pdfaProperty:valueType><pdfaProperty:category>internal</pdfaProperty:category><pdfaProperty:description>The PDF/UA part this document conforms to</pdfaProperty:description></rdf:li>\n\
</rdf:Seq></pdfaSchema:property>\n\
</rdf:li>\n",
            );
        }
        if !xmp.contains("dc:title") {
            let title_xml = xml_escape(safe_title);
            let title_block = format!(
                "\n<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{title_xml}</rdf:li></rdf:Alt></dc:title>\n\
</rdf:Description>\n"
            );
            xmp = insert_before_rdf_close(xmp, &title_block);
        }
    }

    if !extension_schemas.is_empty() {
        let block = format!(
            "\n<rdf:Description rdf:about=\"\"\n\
 xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\"\n\
 xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\"\n\
 xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\">\n\
<pdfaExtension:schemas><rdf:Bag>\n{extension_schemas}</rdf:Bag></pdfaExtension:schemas>\n\
</rdf:Description>\n"
        );
        xmp = insert_before_rdf_close(xmp, &block);
    }

    let xmp_bytes = xmp.into_bytes();
    let meta_head = format!(
        "<</Type /Metadata\n/Subtype /XML\n/Length {}>>",
        xmp_bytes.len()
    )
    .into_bytes();

    if let Some(mid) = existing_meta_id {
        doc.objects.insert(
            mid,
            PdfObj {
                head: meta_head,
                stream: Some(xmp_bytes),
            },
        );
    } else {
        let mid = doc.alloc_id();
        doc.objects.insert(
            mid,
            PdfObj {
                head: meta_head,
                stream: Some(xmp_bytes),
            },
        );
        if let Some(cat) = doc.objects.get_mut(&doc.root_id) {
            cat.head = dict_set_entry(&cat.head, b"/Metadata", format!("{mid} 0 R").as_bytes());
        }
    }

    if is_pdfua {
        // Ensure `/ViewerPreferences << /Type /ViewerPreferences /DisplayDocTitle true >>`
        // and `/MarkInfo << /Type /MarkInfo /Marked true >>` on `/Catalog`.
        if let Some(cat) = doc.objects.get_mut(&doc.root_id) {
            cat.head = dict_set_entry(
                &cat.head,
                b"/ViewerPreferences",
                b"<</Type /ViewerPreferences /DisplayDocTitle true>>",
            );
            if dict_get_value(&cat.head, b"/MarkInfo").is_none() {
                cat.head = dict_set_entry(
                    &cat.head,
                    b"/MarkInfo",
                    b"<</Type /MarkInfo /Marked true>>",
                );
            }
        }
        // Ensure `/Tabs /S` on every `/Page`.
        let page_ids = collect_page_ids(doc);
        for pid in page_ids {
            if let Some(page) = doc.objects.get_mut(&pid) {
                if dict_get_value(&page.head, b"/Tabs").is_none() {
                    page.head = dict_set_entry(&page.head, b"/Tabs", b"/S");
                }
            }
        }
    }

    Ok(())
}

fn insert_before_rdf_close(xmp: String, snippet: &str) -> String {
    if let Some(pos) = xmp.rfind("</rdf:RDF>") {
        let mut out = String::with_capacity(xmp.len() + snippet.len());
        out.push_str(&xmp[..pos]);
        out.push_str(snippet);
        out.push_str(&xmp[pos..]);
        out
    } else {
        xmp
    }
}

// ---------------------------------------------------------------------------
// 4. PDF 2.0 AES-256 R=6 Encryption (ISO 32000-2 Algorithm 2.A / 2.B)
// ---------------------------------------------------------------------------

struct DeterministicRng {
    state: [u8; 32],
    counter: u64,
}

impl DeterministicRng {
    fn new(seed_hex: Option<&str>, doc_bytes: &[u8], user_pw: &str, owner_pw: &str) -> Self {
        let mut hasher = Sha256::new();
        if let Some(hex) = seed_hex.and_then(decode_hex) {
            hasher.update(&hex);
        }
        hasher.update(b"lambda-pdf-aes256-r6-v1:");
        hasher.update((doc_bytes.len() as u64).to_le_bytes());
        hasher.update(&doc_bytes[..doc_bytes.len().min(512)]);
        hasher.update(user_pw.as_bytes());
        hasher.update(b":");
        hasher.update(owner_pw.as_bytes());
        let state: [u8; 32] = hasher.finalize().into();
        Self { state, counter: 0 }
    }

    fn fill(&mut self, out: &mut [u8]) {
        let mut offset = 0;
        while offset < out.len() {
            self.counter = self.counter.wrapping_add(1);
            let mut h = Sha256::new();
            h.update(self.state);
            h.update(self.counter.to_le_bytes());
            let block: [u8; 32] = h.finalize().into();
            let take = (out.len() - offset).min(32);
            out[offset..offset + take].copy_from_slice(&block[..take]);
            offset += take;
        }
    }
}

/// ISO 32000-2 Algorithm 2.B: hardened password hash for R=6 (`V=5`).
fn compute_hash_r6(password: &[u8], salt: &[u8; 8], udata: &[u8]) -> [u8; 32] {
    let pw = &password[..password.len().min(127)];
    let mut k: Vec<u8> = {
        let mut h = Sha256::new();
        h.update(pw);
        h.update(salt);
        h.update(udata);
        h.finalize().to_vec()
    };

    let mut round: usize = 0;
    loop {
        let unit_len = pw.len() + k.len() + udata.len();
        let mut k1 = Vec::with_capacity(unit_len * 64);
        for _ in 0..64 {
            k1.extend_from_slice(pw);
            k1.extend_from_slice(&k);
            k1.extend_from_slice(udata);
        }

        // AES-128-CBC encrypt `k1` in-place with key = k[0..16], iv = k[16..32], no padding.
        // `k1.len()` is always a multiple of 64 (hence multiple of 16).
        aes128_cbc_encrypt_in_place(&k[0..16], &k[16..32], &mut k1);
        let e = k1.as_slice();

        // `big_endian_u128(e[0..16]) % 3`
        let mut first16 = [0u8; 16];
        first16.copy_from_slice(&e[0..16]);
        let rem = u128::from_be_bytes(first16) % 3;

        k = match rem {
            0 => Sha256::digest(e).to_vec(),
            1 => Sha384::digest(e).to_vec(),
            _ => Sha512::digest(e).to_vec(),
        };

        round += 1;
        let last_byte = *e.last().unwrap_or(&0) as usize;
        if round >= 64 && last_byte <= round - 32 {
            break;
        }
    }

    let mut out = [0u8; 32];
    out.copy_from_slice(&k[0..32]);
    out
}

fn aes128_cbc_encrypt_in_place(key: &[u8], iv: &[u8], data: &mut [u8]) {
    let cipher = Aes128::new(GenericArray::from_slice(key));
    let mut prev = [0u8; 16];
    prev.copy_from_slice(iv);
    for chunk in data.chunks_exact_mut(16) {
        for i in 0..16 {
            chunk[i] ^= prev[i];
        }
        let block = GenericArray::from_mut_slice(chunk);
        cipher.encrypt_block(block);
        prev.copy_from_slice(chunk);
    }
}

fn aes256_cbc_encrypt_in_place(key: &[u8; 32], iv: &[u8; 16], data: &mut [u8]) {
    let cipher = Aes256::new(key.into());
    let mut prev = *iv;
    for chunk in data.chunks_exact_mut(16) {
        for i in 0..16 {
            chunk[i] ^= prev[i];
        }
        let block = GenericArray::from_mut_slice(chunk);
        cipher.encrypt_block(block);
        prev.copy_from_slice(chunk);
    }
}

fn aes256_cbc_encrypt_pkcs7(key: &[u8; 32], iv: &[u8; 16], plain: &[u8]) -> Vec<u8> {
    let pad_len = 16 - (plain.len() % 16);
    let ct_len = plain.len() + pad_len;
    let mut out = Vec::with_capacity(16 + ct_len);
    out.extend_from_slice(iv);
    out.extend_from_slice(plain);
    out.resize(16 + ct_len, pad_len as u8);
    aes256_cbc_encrypt_in_place(key, iv, &mut out[16..]);
    out
}

fn compute_permissions_p(enc: &PdfEncryptionInput) -> i32 {
    // ISO 32000-2 Table 24:
    // Bits 1-2 = 0, bits 7-8 = 1 (0x00C0), bits 13-32 = 1 (0xFFFF_F000),
    // bit 10 (0x0200) = accessibility text extraction enabled.
    let mut p: u32 = 0xFFFF_F0C0 | 0x0200;
    match enc.printing.to_ascii_lowercase().as_str() {
        "low" | "lowresolution" => {
            p |= 1 << 2; // bit 3: low-res print
        }
        "high" | "highresolution" | "true" => {
            p |= (1 << 2) | (1 << 11); // bit 3 + bit 12: high-res print
        }
        _ => {}
    }
    if enc.modifying {
        p |= (1 << 3) | (1 << 8) | (1 << 10); // modify + fill forms + assemble
    }
    if enc.copying {
        p |= 1 << 4; // copy/extract text & graphics
    }
    if enc.annotating {
        p |= (1 << 5) | (1 << 8); // annotations + fill forms
    }
    p as i32
}

#[inline(never)]
fn apply_aes256_r6_encryption(
    doc: &mut ParsedPdf,
    enc: &PdfEncryptionInput,
    raw_pdf_bytes: &[u8],
) -> Result<(u32, [u8; 32]), String> {
    // Upgrade PDF header to `%PDF-2.0` for ISO 32000-2 AES-256 R=6 compatibility.
    if doc.header.starts_with(b"%PDF-1.") && doc.header.len() >= 8 {
        doc.header[5] = b'2';
        doc.header[7] = b'0';
    }

    let owner_pw = if enc.owner_password.is_empty() {
        if enc.user_password.is_empty() {
            "lambda-pdf-owner"
        } else {
            enc.user_password.as_str()
        }
    } else {
        enc.owner_password.as_str()
    };

    let mut rng = DeterministicRng::new(
        enc.random_seed_hex.as_deref(),
        raw_pdf_bytes,
        &enc.user_password,
        owner_pw,
    );

    if doc.id_hex.is_none() {
        let mut id = [0u8; 16];
        rng.fill(&mut id);
        doc.id_hex = Some(id);
    }

    let mut file_key = [0u8; 32];
    rng.fill(&mut file_key);

    let mut u_val_salt = [0u8; 8];
    let mut u_key_salt = [0u8; 8];
    let mut o_val_salt = [0u8; 8];
    let mut o_key_salt = [0u8; 8];
    rng.fill(&mut u_val_salt);
    rng.fill(&mut u_key_salt);
    rng.fill(&mut o_val_salt);
    rng.fill(&mut o_key_salt);

    let user_pw_bytes = enc.user_password.as_bytes();
    let owner_pw_bytes = owner_pw.as_bytes();

    // /U (48 bytes) & /UE (32 bytes)
    let u_hash = compute_hash_r6(user_pw_bytes, &u_val_salt, &[]);
    let mut u_entry = [0u8; 48];
    u_entry[0..32].copy_from_slice(&u_hash);
    u_entry[32..40].copy_from_slice(&u_val_salt);
    u_entry[40..48].copy_from_slice(&u_key_salt);

    let ue_key = compute_hash_r6(user_pw_bytes, &u_key_salt, &[]);
    let mut ue_entry = file_key;
    let zero_iv = [0u8; 16];
    aes256_cbc_encrypt_in_place(&ue_key, &zero_iv, &mut ue_entry);

    // /O (48 bytes) & /OE (32 bytes)
    let o_hash = compute_hash_r6(owner_pw_bytes, &o_val_salt, &u_entry);
    let mut o_entry = [0u8; 48];
    o_entry[0..32].copy_from_slice(&o_hash);
    o_entry[32..40].copy_from_slice(&o_val_salt);
    o_entry[40..48].copy_from_slice(&o_key_salt);

    let oe_key = compute_hash_r6(owner_pw_bytes, &o_key_salt, &u_entry);
    let mut oe_entry = file_key;
    aes256_cbc_encrypt_in_place(&oe_key, &zero_iv, &mut oe_entry);

    // /P & /Perms (16 bytes AES-256-ECB)
    let p_val = compute_permissions_p(enc);
    let mut perms_plain = [0u8; 16];
    perms_plain[0..4].copy_from_slice(&(p_val as u32).to_le_bytes());
    perms_plain[4..8].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    perms_plain[8] = b'F'; // /EncryptMetadata false
    perms_plain[9..12].copy_from_slice(b"adb");
    rng.fill(&mut perms_plain[12..16]);

    let mut perms_block = GenericArray::from(perms_plain);
    Aes256::new((&file_key).into()).encrypt_block(&mut perms_block);
    let perms_entry: [u8; 16] = perms_block.into();

    // Identify `/Metadata` object ID so we keep XMP unencrypted (`/EncryptMetadata false`).
    let metadata_id = doc
        .objects
        .get(&doc.root_id)
        .and_then(|cat| extract_indirect_ref(&cat.head, b"/Metadata"));

    // Encrypt every indirect object's strings and streams (except `/Metadata`).
    let obj_ids: Vec<u32> = doc.objects.keys().copied().collect();
    for oid in obj_ids {
        if Some(oid) == metadata_id {
            continue;
        }
        if let Some(obj) = doc.objects.get_mut(&oid) {
            obj.head = encrypt_pdf_strings_in_body(&obj.head, &file_key, &mut rng);
            if let Some(stream) = obj.stream.take() {
                let mut iv = [0u8; 16];
                rng.fill(&mut iv);
                let enc_stream = aes256_cbc_encrypt_pkcs7(&file_key, &iv, &stream);
                let len_str = enc_stream.len().to_string();
                obj.head = dict_set_entry(&obj.head, b"/Length", len_str.as_bytes());
                obj.stream = Some(enc_stream);
            }
        }
    }

    // Create `/Encrypt` dictionary object.
    let enc_head = format!(
        "<</Filter /Standard\n\
/V 5\n\
/R 6\n\
/Length 256\n\
/P {p_val}\n\
/EncryptMetadata false\n\
/O <{}>\n\
/U <{}>\n\
/OE <{}>\n\
/UE <{}>\n\
/Perms <{}>\n\
/CF <</StdCF <</AuthEvent /DocOpen /CFM /AESV3 /Length 32>>>>\n\
/StmF /StdCF\n\
/StrF /StdCF>>",
        encode_hex(&o_entry),
        encode_hex(&u_entry),
        encode_hex(&oe_entry),
        encode_hex(&ue_entry),
        encode_hex(&perms_entry),
    )
    .into_bytes();

    let enc_id = doc.alloc_id();
    doc.objects.insert(
        enc_id,
        PdfObj {
            head: enc_head,
            stream: None,
        },
    );

    Ok((enc_id, file_key))
}

/// Scans a PDF object body (dictionaries/arrays/primitives) and AES-256-CBC encrypts
/// every literal string `(...)` and hex string `<...>` (never touching `<<` / `>>`).
fn encrypt_pdf_strings_in_body(
    body: &[u8],
    file_key: &[u8; 32],
    rng: &mut DeterministicRng,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len() + 64);
    let mut i = 0;
    let len = body.len();

    while i < len {
        match body[i] {
            b'(' => {
                // Parse PDF literal string `(...)` with balanced parens and backslash escapes.
                let (plain, end) = parse_pdf_literal_string(body, i);
                let mut iv = [0u8; 16];
                rng.fill(&mut iv);
                let ct = aes256_cbc_encrypt_pkcs7(file_key, &iv, &plain);
                out.push(b'<');
                out.extend_from_slice(encode_hex(&ct).as_bytes());
                out.push(b'>');
                i = end;
            }
            b'<' if i + 1 < len && body[i + 1] == b'<' => {
                out.extend_from_slice(b"<<");
                i += 2;
            }
            b'>' if i + 1 < len && body[i + 1] == b'>' => {
                out.extend_from_slice(b">>");
                i += 2;
            }
            b'<' => {
                // Parse hex string `<...>`
                let start = i + 1;
                let mut end = start;
                while end < len && body[end] != b'>' {
                    end += 1;
                }
                let hex_str = String::from_utf8_lossy(&body[start..end]);
                let plain = decode_hex_pdf(&hex_str);
                let mut iv = [0u8; 16];
                rng.fill(&mut iv);
                let ct = aes256_cbc_encrypt_pkcs7(file_key, &iv, &plain);
                out.push(b'<');
                out.extend_from_slice(encode_hex(&ct).as_bytes());
                out.push(b'>');
                i = (end + 1).min(len);
            }
            b'%' => {
                // PDF comment until EOL
                while i < len && body[i] != b'\n' && body[i] != b'\r' {
                    out.push(body[i]);
                    i += 1;
                }
            }
            _ => {
                out.push(body[i]);
                i += 1;
            }
        }
    }

    out
}

fn parse_pdf_literal_string(bytes: &[u8], start: usize) -> (Vec<u8>, usize) {
    let len = bytes.len();
    let mut i = start + 1;
    let mut depth = 1i32;
    let mut out = Vec::new();

    while i < len && depth > 0 {
        let b = bytes[i];
        if b == b'\\' && i + 1 < len {
            i += 1;
            match bytes[i] {
                b'n' => {
                    out.push(b'\n');
                    i += 1;
                }
                b'r' => {
                    out.push(b'\r');
                    i += 1;
                }
                b't' => {
                    out.push(b'\t');
                    i += 1;
                }
                b'b' => {
                    out.push(0x08);
                    i += 1;
                }
                b'f' => {
                    out.push(0x0c);
                    i += 1;
                }
                b'\r' => {
                    i += 1;
                    if i < len && bytes[i] == b'\n' {
                        i += 1;
                    }
                }
                b'\n' => {
                    i += 1;
                }
                c @ b'0'..=b'7' => {
                    let mut val = (c - b'0') as u32;
                    i += 1;
                    for _ in 0..2 {
                        if i < len && (b'0'..=b'7').contains(&bytes[i]) {
                            val = (val << 3) | (bytes[i] - b'0') as u32;
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    out.push((val & 0xFF) as u8);
                }
                other => {
                    out.push(other);
                    i += 1;
                }
            }
            continue;
        }
        if b == b'(' {
            depth += 1;
            out.push(b);
            i += 1;
        } else if b == b')' {
            depth -= 1;
            if depth > 0 {
                out.push(b);
            }
            i += 1;
        } else {
            out.push(b);
            i += 1;
        }
    }

    (out, i)
}

// ---------------------------------------------------------------------------
// 5. Serializer & 6. PAdES `/ByteRange` Signature Reservation
// ---------------------------------------------------------------------------

fn serialize_pdf(doc: &ParsedPdf, encrypt_id: Option<u32>) -> (Vec<u8>, usize) {
    let mut out = Vec::with_capacity(doc.objects.len() * 256 + 4096);
    out.extend_from_slice(&doc.header);

    let max_id = doc.objects.keys().copied().max().unwrap_or(0);
    let size = (max_id + 1).max(doc.next_id);
    let mut offsets: Vec<Option<usize>> = vec![None; size as usize];

    for (&id, obj) in &doc.objects {
        if (id as usize) < offsets.len() {
            offsets[id as usize] = Some(out.len());
        }
        let _ = write!(out, "{id} 0 obj\n");
        out.extend_from_slice(&obj.head);
        if let Some(stream) = &obj.stream {
            out.extend_from_slice(b" stream\n");
            out.extend_from_slice(stream);
            out.extend_from_slice(b"\nendstream");
        }
        out.extend_from_slice(b"\nendobj\n");
    }

    let xref_offset = out.len();
    let _ = write!(out, "xref\n0 {size}\n");
    out.extend_from_slice(b"0000000000 65535 f \n");
    for off_opt in offsets.iter().skip(1) {
        if let Some(off) = off_opt {
            let _ = write!(out, "{off:010} 00000 n \n");
        } else {
            out.extend_from_slice(b"0000000000 65535 f \n");
        }
    }

    let _ = write!(out, "trailer\n<</Size {size}\n/Root {} 0 R", doc.root_id);
    if let Some(info_id) = doc.info_id {
        let _ = write!(out, "\n/Info {info_id} 0 R");
    }
    if let Some(enc_id) = encrypt_id {
        let _ = write!(out, "\n/Encrypt {enc_id} 0 R");
    }
    if let Some(id_bytes) = doc.id_hex {
        let hex = encode_hex(&id_bytes);
        let _ = write!(out, "\n/ID [<{hex}> <{hex}>]");
    }
    let _ = write!(out, ">>\nstartxref\n{xref_offset}\n%%EOF\n");

    (out, xref_offset)
}

#[inline(never)]
fn append_signature_reservation(
    mut out: Vec<u8>,
    doc: &ParsedPdf,
    prev_xref_offset: usize,
    encrypt_id: Option<u32>,
    file_key: Option<&[u8; 32]>,
    contents_bytes_len: usize,
) -> Result<Vec<u8>, String> {
    let page_ids = collect_page_ids(doc);
    let page1_id = *page_ids
        .first()
        .ok_or_else(|| "Cannot reserve signature on a PDF with 0 pages.".to_string())?;
    let cat_head = doc
        .objects
        .get(&doc.root_id)
        .ok_or_else(|| "Missing /Catalog object.".to_string())?
        .head
        .clone();
    let page1_head = doc
        .objects
        .get(&page1_id)
        .ok_or_else(|| "Missing first /Page object.".to_string())?
        .head
        .clone();

    let max_existing = doc.objects.keys().copied().max().unwrap_or(0);
    let base_next = (max_existing + 1).max(doc.next_id);
    let sig_id = base_next;
    let widget_id = base_next + 1;
    let new_size = widget_id + 1;

    // Update Page 1 `/Annots` to include `widget_id 0 R`.
    let new_annots = match dict_get_value(&page1_head, b"/Annots") {
        Some(existing) if existing.starts_with(b"[") && existing.ends_with(b"]") => {
            let inner = &existing[1..existing.len() - 1];
            let mut v = Vec::with_capacity(existing.len() + 20);
            v.push(b'[');
            v.extend_from_slice(inner);
            let _ = write!(v, " {widget_id} 0 R]");
            v
        }
        _ => format!("[{widget_id} 0 R]").into_bytes(),
    };
    let updated_page1 = dict_set_entry(&page1_head, b"/Annots", &new_annots);

    // Update `/Catalog` with `/AcroForm << /Fields [widget_id 0 R] /SigFlags 3 >>`.
    let acroform_val = format!("<</Fields [{widget_id} 0 R] /SigFlags 3>>").into_bytes();
    let updated_cat = dict_set_entry(&cat_head, b"/AcroForm", &acroform_val);

    // Optional encryption of `/T` string in Widget when PDF is encrypted (never encrypt `/Contents`!).
    let t_value = if let Some(fkey) = file_key {
        let mut rng = DeterministicRng::new(None, &out, "sig-widget", "t");
        let mut iv = [0u8; 16];
        rng.fill(&mut iv);
        let ct = aes256_cbc_encrypt_pkcs7(fkey, &iv, b"Signature1");
        format!("<{}>", encode_hex(&ct))
    } else {
        "(Signature1)".to_string()
    };

    let widget_head = format!(
        "<</Type /Annot\n/Subtype /Widget\n/FT /Sig\n/T {t_value}\n/V {sig_id} 0 R\n/Rect [0 0 0 0]\n/F 132\n/P {page1_id} 0 R>>"
    )
    .into_bytes();

    // Fixed-width ByteRange placeholder (44 bytes inside `[...]`).
    const BR_PLACEHOLDER: &[u8] = b"[0000000000 0000000000 0000000000 0000000000]";
    let hex_len = contents_bytes_len * 2;

    // Record exact byte offsets for incremental xref.
    let mut updated_entries: Vec<(u32, usize)> = Vec::with_capacity(4);

    // 1. Write `/Type /Sig` object and capture exact ByteRange & `<...>` offsets.
    let sig_obj_offset = out.len();
    updated_entries.push((sig_id, sig_obj_offset));
    let _ = write!(
        out,
        "{sig_id} 0 obj\n<</Type /Sig\n/Filter /Adobe.PPKLite\n/SubFilter /ETSI.CAdES.detached\n/ByteRange "
    );
    let br_offset = out.len();
    out.extend_from_slice(BR_PLACEHOLDER);
    out.extend_from_slice(b"\n/Contents ");
    let contents_lt_offset = out.len();
    out.push(b'<');
    out.resize(out.len() + hex_len, b'0');
    out.push(b'>');
    let contents_after_gt = out.len();
    out.extend_from_slice(b">>\nendobj\n");

    // 2. Write Widget annotation object.
    let widget_offset = out.len();
    updated_entries.push((widget_id, widget_offset));
    let _ = write!(out, "{widget_id} 0 obj\n");
    out.extend_from_slice(&widget_head);
    out.extend_from_slice(b"\nendobj\n");

    // 3. Write updated Page 1 object.
    let page1_offset = out.len();
    updated_entries.push((page1_id, page1_offset));
    let _ = write!(out, "{page1_id} 0 obj\n");
    out.extend_from_slice(&updated_page1);
    out.extend_from_slice(b"\nendobj\n");

    // 4. Write updated Catalog object.
    let cat_offset = out.len();
    updated_entries.push((doc.root_id, cat_offset));
    let _ = write!(out, "{} 0 obj\n", doc.root_id);
    out.extend_from_slice(&updated_cat);
    out.extend_from_slice(b"\nendobj\n");

    // 5. Write incremental xref table (sorted by object ID).
    updated_entries.sort_by_key(|&(id, _)| id);
    let new_xref_offset = out.len();
    out.extend_from_slice(b"xref\n");
    let mut idx = 0;
    while idx < updated_entries.len() {
        let start_id = updated_entries[idx].0;
        let mut end_idx = idx + 1;
        while end_idx < updated_entries.len()
            && updated_entries[end_idx].0 == updated_entries[end_idx - 1].0 + 1
        {
            end_idx += 1;
        }
        let count = end_idx - idx;
        let _ = write!(out, "{start_id} {count}\n");
        for &(_, off) in &updated_entries[idx..end_idx] {
            let _ = write!(out, "{off:010} 00000 n \n");
        }
        idx = end_idx;
    }

    // 6. Write incremental trailer.
    let _ = write!(
        out,
        "trailer\n<</Size {new_size}\n/Root {} 0 R\n/Prev {prev_xref_offset}",
        doc.root_id
    );
    if let Some(info_id) = doc.info_id {
        let _ = write!(out, "\n/Info {info_id} 0 R");
    }
    if let Some(enc_id) = encrypt_id {
        let _ = write!(out, "\n/Encrypt {enc_id} 0 R");
    }
    if let Some(id_bytes) = doc.id_hex {
        let hex = encode_hex(&id_bytes);
        let _ = write!(out, "\n/ID [<{hex}> <{hex}>]");
    }
    let _ = write!(out, ">>\nstartxref\n{new_xref_offset}\n%%EOF\n");

    // 7. Patch `/ByteRange` in-place with exact byte offsets (same byte length, zero offset shift!).
    let second_len = out.len() - contents_after_gt;
    let br_actual = format!("[0 {contents_lt_offset} {contents_after_gt} {second_len}]");
    if br_actual.len() > BR_PLACEHOLDER.len() {
        return Err("PDF size exceeds ByteRange placeholder width.".to_string());
    }
    out[br_offset..br_offset + br_actual.len()].copy_from_slice(br_actual.as_bytes());
    for b in &mut out[br_offset + br_actual.len()..br_offset + BR_PLACEHOLDER.len()] {
        *b = b' ';
    }

    Ok(out)
}

// ---------------------------------------------------------------------------
// Hex Helpers
// ---------------------------------------------------------------------------

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = s
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for pair in clean.chunks_exact(2) {
        let hi = hex_nibble(pair[0])?;
        let lo = hex_nibble(pair[1])?;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn decode_hex_pdf(s: &str) -> Vec<u8> {
    let mut nibbles: Vec<u8> = s
        .bytes()
        .filter_map(hex_nibble)
        .collect();
    if nibbles.len() % 2 != 0 {
        nibbles.push(0);
    }
    nibbles
        .chunks_exact(2)
        .map(|p| (p[0] << 4) | p[1])
        .collect()
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::render_document;
    use crate::request::{PdfMetadataInput, RenderRequest};

    #[test]
    fn r6_hash_is_deterministic_and_32_bytes() {
        let salt = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let h1 = compute_hash_r6(b"secret", &salt, &[]);
        let h2 = compute_hash_r6(b"secret", &salt, &[]);
        let h3 = compute_hash_r6(b"other", &salt, &[]);
        assert_eq!(h1, h2);
        assert_ne!(h1, h3);
    }

    #[test]
    fn pdfa_with_pdfua_describes_every_extension_schema_once() {
        for (level, facturx) in
            [(PdfALevel::PdfA2b, false), (PdfALevel::PdfA3b, false), (PdfALevel::PdfA3b, true)]
        {
            let attachment = PdfAttachmentInput {
                name: "factur-x.xml".to_string(),
                base64: base64::engine::general_purpose::STANDARD.encode(b"<x/>"),
                mime_type: "text/xml".to_string(),
                description: None,
                relationship: "Alternative".to_string(),
            };
            let req = RenderRequest {
                html: "<html lang=\"en\"><body><p>x</p></body></html>".to_string(),
                metadata: Some(PdfMetadataInput {
                    title: Some("t".to_string()),
                    pdfa: Some(level),
                    pdfua: Some(true),
                    ..Default::default()
                }),
                attachments: if facturx { vec![attachment] } else { vec![] },
                ..Default::default()
            };
            let raw = String::from_utf8_lossy(&render_document(&req).unwrap()).into_owned();
            assert_eq!(raw.matches("<pdfaExtension:schemas>").count(), 1);
            assert_eq!(raw.matches("<pdfaSchema:prefix>pdfuaid<").count(), 1);
            assert_eq!(raw.matches("<pdfaSchema:prefix>fx<").count(), facturx as usize);
        }
    }

    #[test]
    fn pdfua_table_headers_have_a_scope() {
        let render = |table: &str, pdfua: bool| {
            let req = RenderRequest {
                html: format!("<html lang=\"en\"><body><table>{table}</table></body></html>"),
                tagged: true,
                metadata: Some(PdfMetadataInput {
                    title: Some("t".to_string()),
                    pdfua: Some(pdfua),
                    ..Default::default()
                }),
                ..Default::default()
            };
            String::from_utf8_lossy(&render_document(&req).unwrap()).into_owned()
        };
        // `(table, column headers, row headers)`
        let cases = [
            ("<thead><tr><th>A<th>B</thead><tr><td>1<td>2", 2, 0),
            ("<tr><th>A<th>B<tr><td>1<td>2", 2, 0),
            ("<tr><th>A<td>1<tr><th>B<td>2", 0, 2),
            // The empty corner cell does not turn the first row into row headers.
            ("<tr><td><th>A<th>B<tr><th>r<td>1<td>2", 2, 1),
            ("<thead><tr><th>A<th>B</thead><tr><th>r<td>2", 2, 1),
            ("<tr><th colspan=2>A<tr><td>1<td>2", 1, 0),
            ("<tr><th scope=row>A<td>1<tr><td>x<th scope=COL>B", 1, 1),
            ("<tr><td>1<td>2", 0, 0),
        ];
        for (table, columns, rows) in cases {
            let raw = render(table, true);
            assert_eq!(raw.matches("/Scope /Column").count(), columns, "{table}");
            assert_eq!(raw.matches("/Scope /Row").count(), rows, "{table}");
            assert!(!raw.contains("TH__"), "{table}");
            // Other documents are spared the extra pass over the finished PDF.
            assert!(!render(table, false).contains("/Scope"), "{table}");
        }
    }

    const SQUARE: &str = "data:image/svg+xml,<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><rect width='9' height='9'/></svg>";

    fn render_body(body: &str, pdfua: bool) -> ParsedPdf {
        let req = RenderRequest {
            html: format!("<html lang=\"en\"><body>{body}</body></html>"),
            tagged: true,
            metadata: Some(PdfMetadataInput {
                title: Some("t".to_string()),
                pdfua: Some(pdfua),
                ..Default::default()
            }),
            ..Default::default()
        };
        parse_pdf(&render_document(&req).unwrap()).unwrap()
    }

    fn struct_elems(doc: &ParsedPdf) -> impl Iterator<Item = &PdfObj> {
        doc.objects.values().filter(|o| o.stream.is_none() && find_subslice(&o.head, b"/StructElem").is_some())
    }

    fn struct_type(obj: &PdfObj) -> String {
        String::from_utf8_lossy(dict_get_value(&obj.head, b"/S").unwrap_or_default()).into_owned()
    }

    /// Painting operators of page content streams that are outside any marked content, and text
    /// hidden in artifacts unless `hidden_text` allows it.
    fn untagged_paint_ops(doc: &ParsedPdf, hidden_text: bool) -> Vec<String> {
        const PAINT: [&str; 12] = ["f", "f*", "S", "s", "B", "B*", "b", "b*", "Tj", "TJ", "Do", "sh"];
        let mut found = Vec::new();
        for obj in doc.objects.values() {
            let Some(raw) = &obj.stream else { continue };
            let data = miniz_oxide::inflate::decompress_to_vec_zlib(raw).unwrap_or_else(|_| raw.clone());
            let text = String::from_utf8_lossy(&data);
            if !text.contains("BDC") || text.contains("begincmap") {
                continue;
            }
            // One entry per open marked content: whether it is an artifact.
            let mut open: Vec<bool> = Vec::new();
            for line in text.lines().map(str::trim) {
                if line.ends_with("BDC") || line.ends_with("BMC") {
                    open.push(line.starts_with("/Artifact"));
                } else if line == "EMC" {
                    open.pop();
                } else if let Some(op) = line.split_whitespace().last().filter(|op| PAINT.contains(op)) {
                    let in_artifact = open.iter().any(|&a| a);
                    if open.is_empty() || (in_artifact && !hidden_text && matches!(op, "Tj" | "TJ")) {
                        found.push(line.to_string());
                    }
                }
            }
        }
        found
    }

    #[test]
    fn pdfua_links_have_contents_under_their_link() {
        let body = format!(
            "<p><a href=\"https://e.com/a\">Caf\u{e9}</a> and <a href=\"#x\"><code>x()</code></a> \
             <a href=\"https://e.com/i\"><img alt=\"Home\" src=\"{SQUARE}\"></a> \
             <a href=\"https://e.com/w\" aria-label=\"Docs\">here</a></p>\
             <a href=\"https://e.com/b\" style=\"display:block\">Block</a><p id=\"x\">t</p>"
        );
        let doc = render_body(&body, true);
        let mut contents: Vec<String> = doc
            .objects
            .values()
            .filter(|o| dict_get_value(&o.head, b"/Subtype") == Some(b"/Link".as_slice()))
            .map(|o| String::from_utf8_lossy(dict_get_value(&o.head, b"/Contents").expect("/Contents")).into_owned())
            .collect();
        contents.sort();
        contents.dedup();
        assert_eq!(contents, ["(Block)", "(Docs)", "(Home)", "(x\\(\\))", "<FEFF00430061006600E9>"]);
        // Every annotation sits under a `Link`, also the one whose text is `Code`.
        let objr: Vec<String> = struct_elems(&doc)
            .filter(|o| find_subslice(&o.head, b"/OBJR").is_some())
            .map(struct_type)
            .collect();
        assert_eq!(objr.len(), 5);
        assert!(objr.iter().all(|s| s.starts_with("/Link")), "{objr:?}");
        // Other documents are spared the extra pass over the finished PDF.
        let plain = render_body(&body, false);
        assert!(plain.objects.values().all(|o| dict_get_value(&o.head, b"/Contents").is_none()
            || dict_get_value(&o.head, b"/Subtype") != Some(b"/Link".as_slice())));
    }

    #[test]
    fn pdfua_leaves_out_links_outside_the_structure_tree() {
        let rows = "<p style=\"height:300px\">row</p>".repeat(6);
        let req = |pdfua: bool| RenderRequest {
            html: format!(
                "<html lang=\"en\"><body><p><a href=\"https://e.com/in\">In</a></p>\
                 <a aria-hidden=\"true\" style=\"display:block\" href=\"https://e.com/h\">Hidden</a>{rows}</body></html>"
            ),
            tagged: true,
            display_header_footer: true,
            header_template: "<div><a href=\"https://e.com/hd\">Site</a></div>".to_string(),
            footer_template: "<div><a href=\"https://e.com/ft\">Page</a></div>".to_string(),
            margin_top_px: 48.0,
            margin_bottom_px: 48.0,
            metadata: Some(PdfMetadataInput {
                title: Some("t".to_string()),
                pdfua: Some(pdfua),
                ..Default::default()
            }),
            ..Default::default()
        };
        let links = |doc: &ParsedPdf| {
            doc.objects.values().filter(|o| dict_get_value(&o.head, b"/Subtype") == Some(b"/Link".as_slice())).count()
        };
        let doc = parse_pdf(&render_document(&req(true)).unwrap()).unwrap();
        assert_eq!(links(&doc), 1);
        // Other documents keep every link.
        let plain = parse_pdf(&render_document(&req(false)).unwrap()).unwrap();
        assert!(links(&plain) > 1);
    }

    #[test]
    fn pdfua_tags_content_that_no_tagged_element_encloses() {
        for body in [
            "Bare text <input aria-label=\"x\" value=\"v\">",
            "<form style=\"border:1px solid red\">Name <input value=\"x\"><br><label><input type=\"checkbox\" checked> Agree</label></form>",
            "<dl><dt><a href=\"https://e.com\">Term</a></dt><dd>Def</dd></dl>",
            "<figure><figcaption>Caption</figcaption></figure><address>A</address><my-el>Custom</my-el>",
            "<div style=\"position:fixed;top:0\"><span style=\"display:block\">Fixed</span></div><p>x</p>",
            "<table role=\"presentation\"><tr><td>Left <a href=\"https://e.com\">link</a></td><td><p>Right</p></td></tr></table>",
            "<table role=\"none\"><caption>C</caption><tr><td>A</td><td><div>B</div></td></tr></table>",
        ] {
            let doc = render_body(body, true);
            assert_eq!(untagged_paint_ops(&doc, false), Vec::<String>::new(), "{body}");
            // A presentation table has no table structure.
            assert!(struct_elems(&doc).all(|o| !matches!(struct_type(&o).as_str(), "/Table" | "/TR" | "/TD")), "{body}");
            for obj in struct_elems(&doc).filter(|o| find_subslice(&o.head, b"/OBJR").is_some()) {
                assert_eq!(struct_type(obj), "/Link", "{body}");
            }
        }
        // What `aria-hidden` hides stays an artifact.
        for body in ["<table aria-hidden=\"true\"><tr><td>A</td><td><div>B</div></td></tr></table><p>x</p>",
            "<div aria-hidden=\"true\"><span style=\"display:block\">Hidden</span></div><p>x</p>"]
        {
            let doc = render_body(body, true);
            assert_eq!(untagged_paint_ops(&doc, true), Vec::<String>::new(), "{body}");
            assert_eq!(struct_elems(&doc).filter(|o| struct_type(o) == "/P").count(), 1, "{body}");
        }
        // A link in an untagged block inside a tagged one keeps its `Link`.
        let doc = render_body("<div><dl><dt><a href=\"https://e.com\">T</a></dt></dl></div>", true);
        assert!(struct_elems(&doc).any(|o| struct_type(o).starts_with("/Link")));
    }

    #[test]
    fn list_item_text_before_a_nested_list_is_in_lbody() {
        let doc = render_body("<ul><li>Two<ul><li>Nested</li></ul></li></ul>", false);
        for li in struct_elems(&doc).filter(|o| struct_type(o) == "/LI") {
            let kids = String::from_utf8_lossy(dict_get_value(&li.head, b"/K").unwrap()).replace(['[', ']'], " ");
            let toks: Vec<&str> = kids.split_whitespace().collect();
            let mut i = 0;
            while i < toks.len() {
                if toks.get(i + 2) == Some(&"R") {
                    i += 3;
                } else {
                    panic!("marked content directly in LI: {kids}");
                }
            }
        }
    }

    #[test]
    fn pdfua_keeps_empty_table_cells() {
        let body = format!(
            "<table><tr><td></td><th>A</th><th colspan=\"2\"></th></tr>\
             <tr><th>B</th><td></td><td>1</td><td><img alt=\"\" src=\"{SQUARE}\"></td></tr>\
             <tr><td style=\"visibility:hidden\">x</td><td style=\"opacity:0\">y</td><td>z</td><td>w</td></tr></table>"
        );
        let doc = render_body(&body, true);
        let cells = struct_elems(&doc).filter(|o| matches!(struct_type(o).as_str(), "/TD" | "/TH")).count();
        assert_eq!(cells, 11);
    }

    #[test]
    fn trailer_id_is_read_from_hex_and_literal_strings() {
        let id: [u8; 16] = *b"n\x06j\xf7mK5\x0b\xb5~dc\xb6Ba8";
        let literal = b"<</Size 3\n/ID [(n\\006j\\367mK5\\013\\265~dc\\266Ba8) (x)]>>";
        assert_eq!(extract_trailer_id(literal), Some(id));
        let hex = format!("<</ID [<{}> <00>]>>", encode_hex(&id));
        assert_eq!(extract_trailer_id(hex.as_bytes()), Some(id));
    }

    #[test]
    fn pdfa3b_embeds_xml_attachment_and_facturx_schema() {
        let xml = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><rsm:CrossIndustryInvoice/>";
        let req = RenderRequest {
            html: "<html lang=\"en\"><head><title>Invoice 42</title></head><body><h1>Invoice #42</h1></body></html>"
                .to_string(),
            metadata: Some(PdfMetadataInput {
                title: Some("Invoice 42".to_string()),
                pdfa: Some(PdfALevel::PdfA3b),
                ..Default::default()
            }),
            attachments: vec![PdfAttachmentInput {
                name: "factur-x.xml".to_string(),
                base64: base64::engine::general_purpose::STANDARD.encode(xml),
                mime_type: "text/xml".to_string(),
                description: Some("Factur-X XML Invoice".to_string()),
                relationship: "Alternative".to_string(),
            }],
            ..Default::default()
        };
        let bytes = render_document(&req).expect("PDF/A-3b render should succeed");
        let raw = String::from_utf8_lossy(&bytes);
        assert!(raw.contains("<pdfaid:part>3</pdfaid:part>"));
        assert!(raw.contains("pdfaExtension:schemas"));
        assert!(raw.contains("fx:DocumentFileName"));
        assert!(raw.contains("/EmbeddedFiles"));
        assert!(raw.contains("/AF ["));
        assert!(raw.contains("/AFRelationship /Alternative"));
        assert!(raw.contains("/Subtype /text#2Fxml"));
        assert!(raw.contains("(factur-x.xml)"));
    }

    #[test]
    fn pdfa_and_encryption_rejected() {
        let req = RenderRequest {
            html: "<p>Secret</p>".to_string(),
            metadata: Some(PdfMetadataInput {
                pdfa: Some(PdfALevel::PdfA2b),
                ..Default::default()
            }),
            encryption: Some(PdfEncryptionInput {
                user_password: "user".to_string(),
                owner_password: "owner".to_string(),
                printing: "high".to_string(),
                modifying: false,
                copying: false,
                annotating: false,
                random_seed_hex: None,
            }),
            ..Default::default()
        };
        assert!(render_document(&req).is_err());
    }

    #[test]
    fn aes256_r6_encryption_emits_pdf20_encrypt_dict() {
        let req = RenderRequest {
            html: "<h1>Confidential</h1><p>Top Secret Body</p>".to_string(),
            encryption: Some(PdfEncryptionInput {
                user_password: "open-sesame".to_string(),
                owner_password: "master-key".to_string(),
                printing: "high".to_string(),
                modifying: false,
                copying: true,
                annotating: false,
                random_seed_hex: None,
            }),
            ..Default::default()
        };
        let bytes = render_document(&req).expect("Encrypted render should succeed");
        assert!(bytes.starts_with(b"%PDF-2.0"));
        let raw = String::from_utf8_lossy(&bytes);
        assert!(raw.contains("/Encrypt "));
        assert!(raw.contains("/V 5"));
        assert!(raw.contains("/R 6"));
        assert!(raw.contains("/CFM /AESV3"));
        assert!(raw.contains("/Perms <"));
        assert!(raw.contains("/OE <"));
        assert!(raw.contains("/UE <"));
    }

    #[test]
    fn pades_signature_reservation_emits_valid_byte_range() {
        let req = RenderRequest {
            html: "<h1>Signed Contract</h1>".to_string(),
            reserve_signature: true,
            signature_contents_bytes: Some(2048),
            ..Default::default()
        };
        let bytes = render_document(&req).expect("Signature reservation render should succeed");
        let raw = String::from_utf8_lossy(&bytes);
        assert!(raw.contains("/Type /Sig"));
        assert!(raw.contains("/SubFilter /ETSI.CAdES.detached"));
        assert!(raw.contains("/AcroForm <</Fields ["));
        let br_idx = raw.find("/ByteRange [0 ").expect("/ByteRange present");
        let br_end = raw[br_idx..].find(']').expect("closing bracket") + br_idx;
        let parts: Vec<usize> = raw[br_idx + 12..br_end]
            .split_ascii_whitespace()
            .map(|s| s.parse::<usize>().unwrap())
            .collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], 0);
        assert_eq!(bytes[parts[1]], b'<');
        assert_eq!(bytes[parts[2] - 1], b'>');
        assert_eq!(parts[2] + parts[3], bytes.len());
        assert_eq!(parts[2] - parts[1] - 2, 2048 * 2);
    }

    // --- Form XObject placement (issue #16) ---

    fn obj(head: &str, stream: Option<&[u8]>) -> PdfObj {
        PdfObj {
            head: head.as_bytes().to_vec(),
            stream: stream.map(<[u8]>::to_vec),
        }
    }

    /// Hand-built document: objects 1 (catalog), 2 (pages), then one page per `page_entries` item
    /// (extra page dictionary entries) from object 10, plus content streams 5 and 6.
    fn synthetic_doc(page_entries: &[&str]) -> ParsedPdf {
        let kids: Vec<String> = (0..page_entries.len()).map(|i| format!("{} 0 R", 10 + i)).collect();
        let mut objects = BTreeMap::new();
        objects.insert(1, obj("<</Type /Catalog\n/Pages 2 0 R>>", None));
        objects.insert(
            2,
            obj(&format!("<</Type /Pages\n/Kids [{}]>>", kids.join(" ")), None),
        );
        let flip = b".75 0 0 -.75 0 800 cm\n";
        objects.insert(5, obj(&format!("<</Length {}>>", flip.len()), Some(flip)));
        objects.insert(6, obj("<</Length 4>>", Some(b"q Q\n")));
        for (i, extra) in page_entries.iter().enumerate() {
            let head = format!("<</Type /Page\n/Parent 2 0 R\n/MediaBox [0 0 600 800]\n{extra}>>");
            objects.insert(10 + i as u32, obj(&head, None));
        }
        ParsedPdf {
            header: b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec(),
            objects,
            root_id: 1,
            info_id: None,
            id_hex: None,
            next_id: 10 + page_entries.len() as u32,
        }
    }

    fn synthetic_form(pages: &[usize], top_pt: f32, is_artifact: bool) -> FormXObjectSpec {
        let sub = synthetic_doc(&["/Resources <<>>\n/Contents 5 0 R"]);
        FormXObjectSpec {
            sub_pdf: serialize_pdf(&sub, None).0,
            width_pt: 100.0,
            height_pt: 20.0,
            placements: pages
                .iter()
                .map(|&emitted_page_idx| FormPlacement {
                    emitted_page_idx,
                    left_pt: 30.0,
                    top_pt,
                })
                .collect(),
            is_artifact,
        }
    }

    fn page_contents(doc: &ParsedPdf, page_idx: usize) -> Vec<(u32, Vec<u8>)> {
        let page = &doc.objects[&collect_page_ids(doc)[page_idx]];
        extract_all_indirect_refs(dict_get_value(&page.head, b"/Contents").expect("/Contents"))
            .into_iter()
            .map(|id| (id, doc.objects[&id].stream.clone().expect("content stream")))
            .collect()
    }

    fn overlay_text(doc: &ParsedPdf, page_idx: usize) -> String {
        String::from_utf8(page_contents(doc, page_idx).pop().unwrap().1).unwrap()
    }

    /// `(final q/Q depth, lowest depth reached)` of string-free content.
    fn q_depth(content: &[u8]) -> (i32, i32) {
        let (mut depth, mut lowest) = (0, 0);
        for tok in content.split(u8::is_ascii_whitespace) {
            match tok {
                b"q" => depth += 1,
                b"Q" => depth -= 1,
                _ => {}
            }
            lowest = lowest.min(depth);
        }
        (depth, lowest)
    }

    #[test]
    fn form_placement_isolates_single_ref_and_array_contents() {
        let mut doc = synthetic_doc(&[
            "/Resources <<>>\n/Contents 5 0 R",
            "/Resources <<>>\n/Contents [5 0 R 6 0 R]",
            "/Resources <<>>",
            "/Resources <<>>\n/Contents 5 0 R",
        ]);
        transplant_form_xobjects(&mut doc, &[synthetic_form(&[0, 1, 2], 50.0, false)]).unwrap();

        // Top edge 50pt below the 800pt page top, 20pt tall: bottom edge at 730.
        let place = "q 1 0 0 1 30.000 730.000 cm /Fm0 Do Q\n";
        let single = page_contents(&doc, 0);
        let array = page_contents(&doc, 1);
        assert_eq!(single.len(), 3);
        assert_eq!(array.len(), 4);
        assert_eq!(single[0].1, b"q\n");
        assert_eq!(single[0].0, array[0].0, "the `q` stream is shared by all pages");
        assert_eq!(single[1].0, 5);
        assert_eq!((array[1].0, array[2].0), (5, 6));
        for page_idx in [0, 1] {
            assert_eq!(overlay_text(&doc, page_idx), format!("Q\n{place}"));
        }

        // Without own content there is nothing to isolate, so no `Q` may appear either.
        assert_eq!(page_contents(&doc, 2).len(), 1);
        assert_eq!(overlay_text(&doc, 2), place);
        // A page without placements is left alone.
        assert_eq!(page_contents(&doc, 3).len(), 1);
    }

    #[test]
    fn several_form_placements_on_a_page_share_one_isolation() {
        let mut doc = synthetic_doc(&["/Resources 7 0 R\n/Contents 5 0 R"]);
        doc.objects.insert(7, obj("<</XObject <</X1 6 0 R>>>>", None));
        let specs: Vec<FormXObjectSpec> = [0.0, 100.0, 200.0, 780.0]
            .iter()
            .map(|&top| synthetic_form(&[0], top, true))
            .collect();
        transplant_form_xobjects(&mut doc, &specs).unwrap();

        let streams = page_contents(&doc, 0);
        assert_eq!(streams.len(), 3, "q + own content + one overlay");
        let all: Vec<u8> = streams.iter().flat_map(|(_, s)| s.clone()).collect();
        assert_eq!(q_depth(&all), (0, 0));

        let overlay = overlay_text(&doc, 0);
        let expected: String = [780, 680, 580, 0]
            .iter()
            .enumerate()
            .map(|(i, y)| {
                format!(
                    "/Artifact <</Type /Pagination>> BDC\nq 1 0 0 1 30.000 {y}.000 cm /Fm{i} Do Q\nEMC\n"
                )
            })
            .collect();
        assert_eq!(overlay, format!("Q\n{expected}"));

        let resources = String::from_utf8_lossy(&doc.objects[&7].head).into_owned();
        for name in ["/X1 ", "/Fm0 ", "/Fm1 ", "/Fm2 ", "/Fm3 "] {
            assert_eq!(resources.matches(name).count(), 1, "{name} in {resources}");
        }
    }

    /// The isolation relies on Skia closing every `q` it opens, even for unrestored canvases.
    #[test]
    fn skia_page_content_is_balanced_after_its_unrestored_flip() {
        use skia_safe::{pdf, ClipOp, Color, Paint, Rect};
        let mut buf = Vec::new();
        let mut meta = pdf::Metadata::default();
        meta.compression_level = pdf::CompressionLevel::None;
        let mut page = pdf::new_document(&mut buf, Some(&meta)).begin_page((600.0, 800.0), None);
        let canvas = page.canvas();
        let rect = Rect::from_xywh(10.0, 10.0, 50.0, 50.0);
        canvas.draw_rect(rect, &Paint::default());
        canvas.save();
        canvas.clip_rect(rect, ClipOp::Intersect, false);
        canvas.rotate(10.0, None);
        canvas.draw_rect(rect, Paint::default().set_color(Color::RED));
        canvas.save_layer_alpha(None, 128);
        canvas.draw_rect(rect, &Paint::default());
        page.end_page().close();

        let doc = parse_pdf(&buf).unwrap();
        let content = page_contents(&doc, 0).pop().unwrap().1;
        let text = String::from_utf8_lossy(&content).into_owned();
        assert!(text.contains("q\n"), "{text}");
        assert_eq!(q_depth(&content), (0, 0), "{text}");
        let first_cm = text.find(" cm").expect("initial flip");
        assert!(!text[..first_cm].contains('q'), "flip is not inside q/Q: {text}");
    }

    fn repeated_blocks_request(width_px: f32, height_px: f32, scale: f32) -> RenderRequest {
        let rows: String = (1..=200)
            .map(|i| format!("<tr><td>Row {i}</td></tr>"))
            .collect();
        RenderRequest {
            html: format!(
                "<div style=\"position:fixed;top:0;left:0\">Letterhead</div>\
<table><thead><tr><th>Name</th></tr></thead><tbody>{rows}</tbody></table>"
            ),
            width_px,
            height_px,
            scale,
            margin_top_px: 80.0,
            margin_right_px: 40.0,
            margin_bottom_px: 60.0,
            margin_left_px: 40.0,
            display_header_footer: true,
            header_template: "<div>Static header</div>".to_string(),
            footer_template: "<div>Static footer</div>".to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn rendered_forms_land_at_their_css_position() {
        for (w, h) in [(816.0, 1056.0), (793.699, 1122.518), (1122.518, 793.699), (333.3, 501.7)] {
            for scale in [0.5, 1.0, 1.5] {
                let bytes = render_document(&repeated_blocks_request(w, h, scale)).unwrap();
                let doc = parse_pdf(&bytes).unwrap();
                let page = &doc.objects[&collect_page_ids(&doc)[1]];
                let page_top = page_top_pt(&page.head).unwrap();
                let overlay = overlay_text(&doc, 1);
                assert!(overlay.starts_with("Q\n"), "{overlay}");

                let xobjects = dict_get_value(
                    dict_get_value(&page.head, b"/Resources").unwrap(),
                    b"/XObject",
                )
                .unwrap();
                // (left, top, width, height) in CSS px from the page's top-left corner, in paint order.
                let placed: Vec<(f32, f32, f32, f32)> = overlay
                    .lines()
                    .filter(|l| l.starts_with("q 1 0 0 1 "))
                    .map(|l| {
                        let t: Vec<&str> = l.split(' ').collect();
                        assert_eq!((t[7], t[9], t[10]), ("cm", "Do", "Q"), "{l}");
                        let form_id = extract_indirect_ref(xobjects, t[8].as_bytes()).unwrap();
                        let bbox = dict_get_value(&doc.objects[&form_id].head, b"/BBox").unwrap();
                        let size: Vec<f32> = String::from_utf8_lossy(&bbox[1..bbox.len() - 1])
                            .split(' ')
                            .map(|n| n.parse().unwrap())
                            .collect();
                        let (form_w, form_h) = (size[2], size[3]);
                        let (x, y): (f32, f32) = (t[5].parse().unwrap(), t[6].parse().unwrap());
                        (
                            x / 0.75,
                            (page_top - y - form_h) / 0.75,
                            form_w / 0.75,
                            form_h / 0.75,
                        )
                    })
                    .collect();

                let ctx = format!("{w}x{h} scale {scale}: {placed:?}");
                let near = |a: f32, b: f32| assert!((a - b).abs() < 0.01, "{a} != {b} in {ctx}");
                let [thead, fixed, header, footer] = placed[..] else {
                    panic!("expected 4 placements in {ctx}");
                };
                // Full content width, so borders and shadows outside the `<thead>` box survive.
                near(thead.0, 40.0);
                near(thead.1, 80.0);
                near(thead.2, w - 80.0);
                near(fixed.0, 40.0);
                near(fixed.1, 80.0);
                near(fixed.2, w - 80.0);
                near(fixed.3, h - 140.0);
                near(header.0, 0.0);
                near(header.1, 0.0);
                near(header.3, 80.0);
                near(footer.0, 0.0);
                near(footer.1, h - 60.0);
                near(footer.3, 60.0);
            }
        }
    }

    #[test]
    fn isolated_contents_survive_encryption_and_signature() {
        let req = RenderRequest {
            encryption: Some(PdfEncryptionInput {
                user_password: "u".to_string(),
                owner_password: "o".to_string(),
                printing: "high".to_string(),
                modifying: false,
                copying: true,
                annotating: false,
                random_seed_hex: None,
            }),
            ..repeated_blocks_request(816.0, 1056.0, 1.0)
        };
        let doc = parse_pdf(&render_document(&req).unwrap()).unwrap();
        let mut save_ids = BTreeSet::new();
        for page_idx in 0..collect_page_ids(&doc).len() {
            let streams = page_contents(&doc, page_idx);
            assert_eq!(streams.len(), 3);
            save_ids.insert(streams[0].0);
            // AES-256-CBC: 16-byte IV plus one padded block for `q\n`.
            assert_eq!(streams[0].1.len(), 32);
            assert_eq!(streams[2].1.len() % 16, 0);
        }
        assert_eq!(save_ids.len(), 1);

        // The signature's incremental update rewrites page 1 and must keep the isolated contents.
        let signed = render_document(&RenderRequest {
            reserve_signature: true,
            ..repeated_blocks_request(816.0, 1056.0, 1.0)
        })
        .unwrap();
        let updated = parse_pdf(&signed).unwrap();
        let page1 = updated
            .objects
            .values()
            .find(|o| find_subslice(&o.head, b"/MediaBox").is_some())
            .expect("page 1 in incremental update");
        let refs = dict_get_value(&page1.head, b"/Contents").map(extract_all_indirect_refs);
        assert_eq!(refs.map(|r| r.len()), Some(3));
        assert!(dict_get_value(&page1.head, b"/Annots").is_some());
    }
}

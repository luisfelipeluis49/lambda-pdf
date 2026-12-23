use std::collections::HashMap;
use std::rc::Rc;

use base64::Engine;
use skia_safe::{
    Canvas, ClipOp, Color, Matrix, Paint, PaintCap, PaintJoin, PaintStyle, Path, PathBuilder,
    PathEffect, PathFillType, Point, RRect, Rect, SamplingOptions, Shader, TextBlobBuilder,
    TileMode,
};

use crate::css::{parse_color, Direction, UnicodeBidi};
use crate::fonts::{CachedFont, FontRegistry, ResolvedFontSlot, TextFontRuns};
use crate::html::decode_html_entities;
use crate::inline::is_css_space;
use crate::missing_glyph::{absent_kind, draw_unshaped, AbsentKind};
use crate::shaping::{
    compute_line_bidi_levels, needs_complex_shaping, reorder_bidi_levels, shape_run_with_options,
    ShapeOptions, ShapedRun,
};

const MAX_SVG_DEPTH: usize = 256;
const MAX_USE_DEPTH: usize = 16;

#[derive(Clone, Debug)]
pub struct SvgCssSimple {
    pub tag: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SvgCssSelector {
    /// Sequence of `(is_direct_child, simple_selector)` from ancestor to target.
    pub parts: Vec<(bool, SvgCssSimple)>,
    pub specificity: (u16, u16, u16),
}

#[derive(Clone, Debug)]
pub struct SvgCssRule {
    pub selectors: Vec<SvgCssSelector>,
    pub decls: Vec<(String, String)>,
    pub order: usize,
}

#[derive(Clone, Debug)]
pub struct ParsedSvg {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub view_box: Option<(f32, f32, f32, f32)>,
    pub preserve_aspect_ratio: String,
    pub root: SvgNode,
    pub defs: HashMap<String, SvgGradient>,
    pub id_map: HashMap<String, Vec<usize>>,
    pub css_rules: Vec<SvgCssRule>,
}

impl ParsedSvg {
    pub fn get_by_id(&self, id: &str) -> Option<&SvgNode> {
        let path = self.id_map.get(id)?;
        let mut cur = &self.root;
        for &idx in path {
            cur = cur.children.get(idx)?;
        }
        Some(cur)
    }
}

#[derive(Clone, Debug)]
pub struct SvgNode {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<SvgNode>,
}

impl SvgNode {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgCoord {
    pub value: f32,
    pub is_percent: bool,
}

impl SvgCoord {
    fn number(v: f32) -> Self {
        Self {
            value: v,
            is_percent: false,
        }
    }

    fn percent(v: f32) -> Self {
        Self {
            value: v,
            is_percent: true,
        }
    }

    fn resolve_bbox(self) -> f32 {
        if self.is_percent {
            self.value / 100.0
        } else {
            self.value
        }
    }

    fn resolve_user_space(self, basis: f32) -> f32 {
        if self.is_percent {
            basis * (self.value / 100.0)
        } else {
            self.value
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GradientUnits {
    ObjectBoundingBox,
    UserSpaceOnUse,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SvgGradientStop {
    pub offset: f32,
    pub color: Color,
    pub opacity: f32,
}

#[derive(Clone, Debug)]
pub enum SvgGradient {
    Linear {
        x1: SvgCoord,
        y1: SvgCoord,
        x2: SvgCoord,
        y2: SvgCoord,
        units: GradientUnits,
        spread: TileMode,
        stops: Vec<SvgGradientStop>,
        transform: Option<String>,
        href: Option<String>,
    },
    Radial {
        cx: SvgCoord,
        cy: SvgCoord,
        r: SvgCoord,
        fx: Option<SvgCoord>,
        fy: Option<SvgCoord>,
        units: GradientUnits,
        spread: TileMode,
        stops: Vec<SvgGradientStop>,
        transform: Option<String>,
        href: Option<String>,
    },
}

impl ParsedSvg {
    /// Returns the intrinsic CSS pixel size `(width, height)` of the SVG.
    pub fn intrinsic_size(&self) -> (f32, f32) {
        let valid_w = self.width.filter(|&w| w.is_finite() && w > 0.0);
        let valid_h = self.height.filter(|&h| h.is_finite() && h > 0.0);
        let valid_vb = self
            .view_box
            .filter(|&(_, _, vw, vh)| vw.is_finite() && vh.is_finite() && vw > 0.0 && vh > 0.0);

        match (valid_w, valid_h, valid_vb) {
            (Some(w), Some(h), _) => (w, h),
            (Some(w), None, Some((_, _, vw, vh))) => (w, w * (vh / vw)),
            (Some(w), None, None) => (w, 150.0),
            (None, Some(h), Some((_, _, vw, vh))) => (h * (vw / vh), h),
            (None, Some(h), None) => (300.0, h),
            (None, None, Some((_, _, vw, vh))) => (vw, vh),
            (None, None, None) => (300.0, 150.0),
        }
    }
}

/// Checks whether raw bytes appear to be an SVG XML document.
pub fn looks_like_svg_bytes(bytes: &[u8]) -> bool {
    let mut slice = bytes;
    if slice.starts_with(&[0xEF, 0xBB, 0xBF]) {
        slice = &slice[3..];
    }
    let start = slice
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(slice.len());
    let trimmed = &slice[start..];
    if trimmed.is_empty() || trimmed[0] != b'<' {
        return false;
    }
    let prefix_len = trimmed.len().min(512);
    let Ok(head) = std::str::from_utf8(&trimmed[..prefix_len]) else {
        // Might have sliced mid-codepoint; check valid UTF-8 prefix.
        let valid = match std::str::from_utf8(&trimmed[..prefix_len]) {
            Ok(s) => s,
            Err(e) => std::str::from_utf8(&trimmed[..e.valid_up_to()]).unwrap_or(""),
        };
        return contains_svg_open_tag(valid);
    };
    contains_svg_open_tag(head)
}

fn contains_svg_open_tag(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if bytes[i] == b'<'
            && bytes[i + 1..i + 4].eq_ignore_ascii_case(b"svg")
            && (i + 4 == bytes.len()
                || bytes[i + 4].is_ascii_whitespace()
                || bytes[i + 4] == b'>'
                || bytes[i + 4] == b'/')
        {
            return true;
        }
        i += 1;
    }
    false
}

/// Decodes `data:image/svg+xml;base64,...`, `data:image/svg+xml;charset=utf-8,...`,
/// `data:image/svg+xml;utf8,...`, or plain `data:image/svg+xml,...` URIs into SVG XML.
pub fn decode_svg_data_uri(src: &str) -> Option<String> {
    let s = src.trim();
    if s.len() < 19 {
        return None;
    }
    let prefix = &s.as_bytes()[..18];
    if !prefix.eq_ignore_ascii_case(b"data:image/svg+xml") {
        return None;
    }
    let rest = &s[18..];
    if !rest.starts_with(',') && !rest.starts_with(';') {
        return None;
    }
    let (params, payload) = rest.split_once(',')?;
    let is_base64 = params
        .split(';')
        .any(|part| part.trim().eq_ignore_ascii_case("base64"));

    let decoded = if is_base64 {
        let bytes = decode_base64_tolerant(payload)?;
        String::from_utf8(bytes).ok()?
    } else {
        let bytes = percent_decode_bytes(payload);
        String::from_utf8(bytes)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
    };

    if decoded.trim().is_empty() {
        None
    } else {
        Some(decoded)
    }
}

fn decode_base64_tolerant(payload: &str) -> Option<Vec<u8>> {
    let raw = if payload.contains('%') {
        let decoded = percent_decode_bytes(payload);
        String::from_utf8(decoded).ok()?
    } else {
        payload.to_string()
    };
    let clean: Vec<u8> = raw
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(&clean)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&clean))
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(&clean))
        .ok()
}

fn percent_decode_bytes(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Lightweight, panic-free XML parser for SVG
// ---------------------------------------------------------------------------

pub fn parse_svg(xml: &str) -> Option<ParsedSvg> {
    let input = xml.trim_start_matches('\u{FEFF}');
    let mut parser = XmlParser::new(input);
    let nodes = parser.parse_children(None, 0);
    let root = find_svg_root(nodes)?;

    let width = root.attr("width").and_then(parse_svg_length_px);
    let height = root.attr("height").and_then(parse_svg_length_px);
    let view_box = root.attr("viewBox").and_then(parse_view_box);
    let preserve_aspect_ratio = root
        .attr("preserveAspectRatio")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("xMidYMid meet")
        .to_string();

    let mut defs: HashMap<String, SvgGradient> = HashMap::new();
    collect_gradients(&root, &mut defs);
    resolve_gradient_hrefs(&mut defs);

    let mut id_map: HashMap<String, Vec<usize>> = HashMap::new();
    let mut path_buf: Vec<usize> = Vec::new();
    let mut css_rules: Vec<SvgCssRule> = Vec::new();
    let mut css_order: usize = 0;
    index_svg_ids_and_styles(&root, &mut path_buf, &mut id_map, &mut css_rules, &mut css_order);

    Some(ParsedSvg {
        width,
        height,
        view_box,
        preserve_aspect_ratio,
        root,
        defs,
        id_map,
        css_rules,
    })
}

fn index_svg_ids_and_styles(
    node: &SvgNode,
    path: &mut Vec<usize>,
    id_map: &mut HashMap<String, Vec<usize>>,
    css_rules: &mut Vec<SvgCssRule>,
    css_order: &mut usize,
) {
    if let Some(id) = node.attr("id").map(str::trim).filter(|s| !s.is_empty()) {
        id_map.entry(id.to_string()).or_insert_with(|| path.clone());
    }
    if node.tag == "style" {
        let mut raw = String::new();
        for ch in &node.children {
            if ch.tag == "#text" {
                raw.push_str(&ch.text);
            }
        }
        if !raw.is_empty() {
            parse_svg_css_rules(&raw, css_rules, css_order);
        }
        return;
    }
    for (idx, ch) in node.children.iter().enumerate() {
        path.push(idx);
        index_svg_ids_and_styles(ch, path, id_map, css_rules, css_order);
        path.pop();
    }
}

#[inline(never)]
fn parse_svg_css_rules(css: &str, out: &mut Vec<SvgCssRule>, order: &mut usize) {
    // Strip /* ... */ comments.
    let bytes = css.as_bytes();
    let mut clean = String::with_capacity(css.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            let ch_len = css[i..].chars().next().map_or(1, char::len_utf8);
            clean.push_str(&css[i..i + ch_len]);
            i += ch_len;
        }
    }

    let mut pos = 0usize;
    let cbytes = clean.as_bytes();
    while pos < cbytes.len() {
        while pos < cbytes.len() && cbytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= cbytes.len() {
            break;
        }
        // Skip @-rules like @media / @font-face cleanly.
        if cbytes[pos] == b'@' {
            while pos < cbytes.len() && cbytes[pos] != b'{' && cbytes[pos] != b';' {
                pos += 1;
            }
            if pos < cbytes.len() && cbytes[pos] == b';' {
                pos += 1;
            } else if pos < cbytes.len() && cbytes[pos] == b'{' {
                let mut depth = 1usize;
                pos += 1;
                while pos < cbytes.len() && depth > 0 {
                    if cbytes[pos] == b'{' {
                        depth += 1;
                    } else if cbytes[pos] == b'}' {
                        depth -= 1;
                    }
                    pos += 1;
                }
            }
            continue;
        }
        let sel_start = pos;
        while pos < cbytes.len() && cbytes[pos] != b'{' {
            pos += 1;
        }
        if pos >= cbytes.len() {
            break;
        }
        let sel_str = clean[sel_start..pos].trim();
        pos += 1; // skip '{'
        let body_start = pos;
        let mut depth = 1usize;
        while pos < cbytes.len() && depth > 0 {
            if cbytes[pos] == b'{' {
                depth += 1;
            } else if cbytes[pos] == b'}' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            pos += 1;
        }
        let body = &clean[body_start..pos];
        if pos < cbytes.len() && cbytes[pos] == b'}' {
            pos += 1;
        }

        let decls: Vec<(String, String)> = parse_inline_style_pairs(body)
            .into_iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
            .collect();
        if decls.is_empty() {
            continue;
        }
        let selectors: Vec<SvgCssSelector> = sel_str
            .split(',')
            .filter_map(parse_svg_selector)
            .collect();
        if !selectors.is_empty() {
            *order += 1;
            out.push(SvgCssRule {
                selectors,
                decls,
                order: *order,
            });
        }
    }
}

fn parse_svg_selector(raw: &str) -> Option<SvgCssSelector> {
    let mut parts: Vec<(bool, SvgCssSimple)> = Vec::new();
    let mut next_direct = false;
    let mut spec = (0u16, 0u16, 0u16);

    // Split on whitespace and `>` combinators.
    let mut s = raw.trim();
    while !s.is_empty() {
        if let Some(rest) = s.strip_prefix('>') {
            next_direct = true;
            s = rest.trim_start();
            continue;
        }
        let end = s
            .find(|c: char| c.is_ascii_whitespace() || c == '>')
            .unwrap_or(s.len());
        let tok = &s[..end];
        s = s[end..].trim_start();
        if tok.is_empty() {
            continue;
        }
        let simple = parse_svg_simple(tok)?;
        if simple.id.is_some() {
            spec.0 += 1;
        }
        spec.1 += simple.classes.len() as u16;
        if simple.tag.is_some() {
            spec.2 += 1;
        }
        parts.push((next_direct, simple));
        next_direct = false;
    }
    if parts.is_empty() {
        None
    } else {
        Some(SvgCssSelector {
            parts,
            specificity: spec,
        })
    }
}

fn parse_svg_simple(tok: &str) -> Option<SvgCssSimple> {
    // Strip pseudo-classes if any (unsupported in SVG static render).
    if tok.contains(':') || tok.contains('[') {
        return None;
    }
    let mut tag: Option<String> = None;
    let mut id: Option<String> = None;
    let mut classes: Vec<String> = Vec::new();
    let bytes = tok.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let kind = bytes[i];
        if kind == b'#' || kind == b'.' {
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != b'#' && bytes[i] != b'.' {
                i += 1;
            }
            let ident = &tok[start..i];
            if ident.is_empty() {
                return None;
            }
            if kind == b'#' {
                id = Some(ident.to_string());
            } else {
                classes.push(ident.to_string());
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'#' && bytes[i] != b'.' {
                i += 1;
            }
            let t = &tok[start..i];
            if t != "*" && !t.is_empty() {
                tag = Some(t.to_string());
            }
        }
    }
    Some(SvgCssSimple { tag, id, classes })
}

fn svg_simple_matches(simple: &SvgCssSimple, node: &SvgNode) -> bool {
    if let Some(ref t) = simple.tag {
        if !node.tag.eq_ignore_ascii_case(t) {
            return false;
        }
    }
    if let Some(ref id) = simple.id {
        if node.attr("id").map(str::trim) != Some(id.as_str()) {
            return false;
        }
    }
    if !simple.classes.is_empty() {
        let cls_attr = node.attr("class").unwrap_or("");
        for wanted in &simple.classes {
            if !cls_attr.split_ascii_whitespace().any(|c| c == wanted) {
                return false;
            }
        }
    }
    true
}

fn svg_selector_matches(sel: &SvgCssSelector, node: &SvgNode, ancestors: &[&SvgNode]) -> bool {
    let Some((_, last)) = sel.parts.last() else {
        return false;
    };
    if !svg_simple_matches(last, node) {
        return false;
    }
    if sel.parts.len() == 1 {
        return true;
    }
    let mut anc_idx = ancestors.len();
    for p_idx in (0..sel.parts.len() - 1).rev() {
        let direct = sel.parts[p_idx + 1].0;
        let needed = &sel.parts[p_idx].1;
        if direct {
            if anc_idx == 0 {
                return false;
            }
            anc_idx -= 1;
            if !svg_simple_matches(needed, ancestors[anc_idx]) {
                return false;
            }
        } else {
            let mut found = false;
            while anc_idx > 0 {
                anc_idx -= 1;
                if svg_simple_matches(needed, ancestors[anc_idx]) {
                    found = true;
                    break;
                }
            }
            if !found {
                return false;
            }
        }
    }
    true
}

fn find_svg_root(nodes: Vec<SvgNode>) -> Option<SvgNode> {
    for node in nodes {
        if node.tag == "svg" || node.tag.eq_ignore_ascii_case("svg") {
            return Some(node);
        }
        if !node.children.is_empty() {
            if let Some(found) = find_svg_root(node.children) {
                return Some(found);
            }
        }
    }
    None
}

struct XmlParser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> XmlParser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    #[inline]
    fn rest(&self) -> &'a str {
        &self.src[self.pos..]
    }

    #[inline]
    fn rest_bytes(&self) -> &'a [u8] {
        &self.bytes[self.pos..]
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn parse_children(&mut self, parent_tag: Option<&str>, depth: usize) -> Vec<SvgNode> {
        let mut children = Vec::new();
        if depth >= MAX_SVG_DEPTH {
            return children;
        }

        while self.pos < self.bytes.len() {
            if self.bytes[self.pos] == b'<' {
                let rem = self.rest_bytes();
                // Comment: <!-- ... -->
                if rem.starts_with(b"<!--") {
                    self.pos += 4;
                    if let Some(off) = self.rest().find("-->") {
                        self.pos += off + 3;
                    } else {
                        self.pos = self.bytes.len();
                    }
                    continue;
                }
                // CDATA: <![CDATA[ ... ]]>
                if rem.starts_with(b"<![CDATA[") {
                    self.pos += 9;
                    let text = if let Some(off) = self.rest().find("]]>") {
                        let s = &self.src[self.pos..self.pos + off];
                        self.pos += off + 3;
                        s
                    } else {
                        let s = &self.src[self.pos..];
                        self.pos = self.bytes.len();
                        s
                    };
                    if !text.is_empty() {
                        children.push(SvgNode {
                            tag: "#text".to_string(),
                            attrs: Vec::new(),
                            text: text.to_string(),
                            children: Vec::new(),
                        });
                    }
                    continue;
                }
                // Processing instruction: <? ... ?>
                if rem.starts_with(b"<?") {
                    self.pos += 2;
                    if let Some(off) = self.rest().find("?>") {
                        self.pos += off + 2;
                    } else {
                        self.pos = self.bytes.len();
                    }
                    continue;
                }
                // Declaration: <!DOCTYPE ...> or <!ENTITY ...>
                if rem.starts_with(b"<!") {
                    self.skip_declaration();
                    continue;
                }
                // Closing tag: </tag>
                if rem.starts_with(b"</") {
                    let saved = self.pos;
                    self.pos += 2;
                    self.skip_ws();
                    let name = self.read_name();
                    while self.pos < self.bytes.len() && self.bytes[self.pos] != b'>' {
                        self.pos += 1;
                    }
                    if self.pos < self.bytes.len() && self.bytes[self.pos] == b'>' {
                        self.pos += 1;
                    }
                    if let Some(pt) = parent_tag {
                        if name == pt || name.eq_ignore_ascii_case(pt) {
                            return children;
                        }
                        // Mismatched closing tag: if empty name just ignore; otherwise
                        // rewind only if it looks like an ancestor closing tag? No — simply
                        // ignore stray closing tags inside malformed SVG unless it matches parent.
                        let _ = saved;
                        continue;
                    } else {
                        continue;
                    }
                }
                // Opening tag: <tag ...> or <tag ... />
                if let Some(node) = self.parse_element(depth) {
                    children.push(node);
                    continue;
                }
                // Lone '<' that wasn't a valid tag -> treat as text character.
                self.pos += 1;
                children.push(SvgNode {
                    tag: "#text".to_string(),
                    attrs: Vec::new(),
                    text: "<".to_string(),
                    children: Vec::new(),
                });
                continue;
            }

            // Read text until next '<'.
            let start = self.pos;
            if let Some(off) = self.rest().find('<') {
                self.pos += off;
            } else {
                self.pos = self.bytes.len();
            }
            let raw = &self.src[start..self.pos];
            if !raw.is_empty() {
                let decoded = decode_html_entities(raw);
                children.push(SvgNode {
                    tag: "#text".to_string(),
                    attrs: Vec::new(),
                    text: decoded,
                    children: Vec::new(),
                });
            }
        }

        children
    }

    fn skip_declaration(&mut self) {
        self.pos += 2; // skip "<!"
        let mut bracket_depth = 0usize;
        let mut quote: Option<u8> = None;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
                continue;
            }
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'[' => bracket_depth += 1,
                b']' => bracket_depth = bracket_depth.saturating_sub(1),
                b'>' if bracket_depth == 0 => break,
                _ => {}
            }
        }
    }

    fn read_name(&mut self) -> &'a str {
        let start = self.pos;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b':' || b == b'.' {
                self.pos += 1;
            } else {
                break;
            }
        }
        &self.src[start..self.pos]
    }

    fn parse_element(&mut self, depth: usize) -> Option<SvgNode> {
        let saved = self.pos;
        if self.pos >= self.bytes.len() || self.bytes[self.pos] != b'<' {
            return None;
        }
        self.pos += 1;
        if self.pos >= self.bytes.len()
            || !(self.bytes[self.pos].is_ascii_alphabetic() || self.bytes[self.pos] == b'_')
        {
            self.pos = saved;
            return None;
        }
        let raw_name = self.read_name();
        if raw_name.is_empty() {
            self.pos = saved;
            return None;
        }
        // Strip namespace prefix like `svg:path` -> `path`.
        let tag_name = raw_name
            .rsplit_once(':')
            .map_or(raw_name, |(_, local)| local)
            .to_string();

        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;

        loop {
            self.skip_ws();
            if self.pos >= self.bytes.len() {
                break;
            }
            let b = self.bytes[self.pos];
            if b == b'>' {
                self.pos += 1;
                break;
            }
            if b == b'/' && self.pos + 1 < self.bytes.len() && self.bytes[self.pos + 1] == b'>' {
                self_closing = true;
                self.pos += 2;
                break;
            }
            let attr_name = self.read_name();
            if attr_name.is_empty() {
                // Skip unexpected byte to guarantee forward progress.
                self.pos += 1;
                continue;
            }
            self.skip_ws();
            let val = if self.pos < self.bytes.len() && self.bytes[self.pos] == b'=' {
                self.pos += 1;
                self.skip_ws();
                self.read_attr_value()
            } else {
                String::new()
            };
            attrs.push((attr_name.to_string(), val));
        }

        let children = if self_closing {
            Vec::new()
        } else {
            self.parse_children(Some(&tag_name), depth + 1)
        };

        Some(SvgNode {
            tag: tag_name,
            attrs,
            text: String::new(),
            children,
        })
    }

    fn read_attr_value(&mut self) -> String {
        if self.pos >= self.bytes.len() {
            return String::new();
        }
        let b = self.bytes[self.pos];
        if b == b'"' || b == b'\'' {
            let quote = b;
            self.pos += 1;
            let start = self.pos;
            while self.pos < self.bytes.len() && self.bytes[self.pos] != quote {
                self.pos += 1;
            }
            let raw = &self.src[start..self.pos];
            if self.pos < self.bytes.len() && self.bytes[self.pos] == quote {
                self.pos += 1;
            }
            decode_html_entities(raw)
        } else {
            let start = self.pos;
            while self.pos < self.bytes.len() {
                let c = self.bytes[self.pos];
                if c.is_ascii_whitespace() || c == b'>' || c == b'/' {
                    break;
                }
                self.pos += 1;
            }
            decode_html_entities(&self.src[start..self.pos])
        }
    }
}

// ---------------------------------------------------------------------------
// Length, viewBox, and gradient parsing
// ---------------------------------------------------------------------------

fn parse_svg_length_px(val: &str) -> Option<f32> {
    let s = val.trim();
    if s.is_empty() || s.ends_with('%') {
        return None;
    }
    let (num_str, factor) = if let Some(n) = s.strip_suffix("px") {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix("pt") {
        (n, 96.0 / 72.0)
    } else if let Some(n) = s.strip_suffix("pc") {
        (n, 16.0)
    } else if let Some(n) = s.strip_suffix("in") {
        (n, 96.0)
    } else if let Some(n) = s.strip_suffix("cm") {
        (n, 96.0 / 2.54)
    } else if let Some(n) = s.strip_suffix("mm") {
        (n, 96.0 / 25.4)
    } else {
        (s, 1.0)
    };
    let n = num_str.trim().parse::<f32>().ok()?;
    if n.is_finite() && n >= 0.0 {
        Some(n * factor)
    } else {
        None
    }
}

fn parse_svg_coord(val: &str) -> Option<SvgCoord> {
    let s = val.trim();
    if let Some(p) = s.strip_suffix('%') {
        let n = p.trim().parse::<f32>().ok()?;
        if n.is_finite() {
            return Some(SvgCoord::percent(n));
        }
        return None;
    }
    let (num_str, factor) = if let Some(n) = s.strip_suffix("px") {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix("pt") {
        (n, 96.0 / 72.0)
    } else if let Some(n) = s.strip_suffix("cm") {
        (n, 96.0 / 2.54)
    } else if let Some(n) = s.strip_suffix("mm") {
        (n, 96.0 / 25.4)
    } else if let Some(n) = s.strip_suffix("in") {
        (n, 96.0)
    } else {
        (s, 1.0)
    };
    let n = num_str.trim().parse::<f32>().ok()?;
    if n.is_finite() {
        Some(SvgCoord::number(n * factor))
    } else {
        None
    }
}

fn parse_length_with_basis(val: &str, basis: f32, font_size: f32) -> Option<f32> {
    let s = val.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(p) = s.strip_suffix('%') {
        let n = p.trim().parse::<f32>().ok()?;
        return n.is_finite().then_some(basis * (n / 100.0));
    }
    if let Some(em) = s.strip_suffix("em") {
        if !em.ends_with('r') {
            let n = em.trim().parse::<f32>().ok()?;
            return n.is_finite().then_some(n * font_size);
        }
    }
    if let Some(rem) = s.strip_suffix("rem") {
        let n = rem.trim().parse::<f32>().ok()?;
        return n.is_finite().then_some(n * 16.0);
    }
    let (num_str, factor) = if let Some(n) = s.strip_suffix("px") {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix("pt") {
        (n, 96.0 / 72.0)
    } else if let Some(n) = s.strip_suffix("pc") {
        (n, 16.0)
    } else if let Some(n) = s.strip_suffix("in") {
        (n, 96.0)
    } else if let Some(n) = s.strip_suffix("cm") {
        (n, 96.0 / 2.54)
    } else if let Some(n) = s.strip_suffix("mm") {
        (n, 96.0 / 25.4)
    } else {
        (s, 1.0)
    };
    let n = num_str.trim().parse::<f32>().ok()?;
    n.is_finite().then_some(n * factor)
}

fn parse_view_box(val: &str) -> Option<(f32, f32, f32, f32)> {
    let nums = parse_number_list(val);
    if nums.len() >= 4 && nums[2] > 0.0 && nums[3] > 0.0 {
        Some((nums[0], nums[1], nums[2], nums[3]))
    } else {
        None
    }
}

fn parse_number_list(input: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let mut cursor = NumCursor::new(input);
    while let Some(v) = cursor.next_f32() {
        out.push(v);
    }
    out
}

fn collect_gradients(node: &SvgNode, defs: &mut HashMap<String, SvgGradient>) {
    match node.tag.as_str() {
        "linearGradient" => {
            if let Some(id) = node.attr("id").map(str::trim).filter(|s| !s.is_empty()) {
                let x1 = node
                    .attr("x1")
                    .and_then(parse_svg_coord)
                    .unwrap_or_else(|| SvgCoord::percent(0.0));
                let y1 = node
                    .attr("y1")
                    .and_then(parse_svg_coord)
                    .unwrap_or_else(|| SvgCoord::percent(0.0));
                let x2 = node
                    .attr("x2")
                    .and_then(parse_svg_coord)
                    .unwrap_or_else(|| SvgCoord::percent(100.0));
                let y2 = node
                    .attr("y2")
                    .and_then(parse_svg_coord)
                    .unwrap_or_else(|| SvgCoord::percent(0.0));
                let units = parse_gradient_units(node.attr("gradientUnits"));
                let spread = parse_spread_method(node.attr("spreadMethod"));
                let stops = parse_gradient_stops(node);
                let transform = node.attr("gradientTransform").map(str::to_string);
                let href = node
                    .attr("href")
                    .or_else(|| node.attr("xlink:href"))
                    .and_then(|s| s.trim().strip_prefix('#'))
                    .map(str::to_string);
                defs.insert(
                    id.to_string(),
                    SvgGradient::Linear {
                        x1,
                        y1,
                        x2,
                        y2,
                        units,
                        spread,
                        stops,
                        transform,
                        href,
                    },
                );
            }
        }
        "radialGradient" => {
            if let Some(id) = node.attr("id").map(str::trim).filter(|s| !s.is_empty()) {
                let cx = node
                    .attr("cx")
                    .and_then(parse_svg_coord)
                    .unwrap_or_else(|| SvgCoord::percent(50.0));
                let cy = node
                    .attr("cy")
                    .and_then(parse_svg_coord)
                    .unwrap_or_else(|| SvgCoord::percent(50.0));
                let r = node
                    .attr("r")
                    .and_then(parse_svg_coord)
                    .unwrap_or_else(|| SvgCoord::percent(50.0));
                let fx = node.attr("fx").and_then(parse_svg_coord);
                let fy = node.attr("fy").and_then(parse_svg_coord);
                let units = parse_gradient_units(node.attr("gradientUnits"));
                let spread = parse_spread_method(node.attr("spreadMethod"));
                let stops = parse_gradient_stops(node);
                let transform = node.attr("gradientTransform").map(str::to_string);
                let href = node
                    .attr("href")
                    .or_else(|| node.attr("xlink:href"))
                    .and_then(|s| s.trim().strip_prefix('#'))
                    .map(str::to_string);
                defs.insert(
                    id.to_string(),
                    SvgGradient::Radial {
                        cx,
                        cy,
                        r,
                        fx,
                        fy,
                        units,
                        spread,
                        stops,
                        transform,
                        href,
                    },
                );
            }
        }
        _ => {
            for ch in &node.children {
                collect_gradients(ch, defs);
            }
        }
    }
}

fn resolve_gradient_hrefs(defs: &mut HashMap<String, SvgGradient>) {
    let keys: Vec<String> = defs.keys().cloned().collect();
    for key in keys {
        let (needs_stops, href) = match defs.get(&key) {
            Some(SvgGradient::Linear { stops, href, .. })
            | Some(SvgGradient::Radial { stops, href, .. }) => (stops.is_empty(), href.clone()),
            None => continue,
        };
        if !needs_stops {
            continue;
        }
        let mut cur = href;
        let mut hops = 0;
        let mut inherited_stops = None;
        while let Some(target_id) = cur {
            if hops >= 8 {
                break;
            }
            hops += 1;
            match defs.get(&target_id) {
                Some(SvgGradient::Linear { stops, href, .. })
                | Some(SvgGradient::Radial { stops, href, .. }) => {
                    if !stops.is_empty() {
                        inherited_stops = Some(stops.clone());
                        break;
                    }
                    cur = href.clone();
                }
                None => break,
            }
        }
        if let Some(new_stops) = inherited_stops {
            if let Some(
                SvgGradient::Linear { stops, .. } | SvgGradient::Radial { stops, .. },
            ) = defs.get_mut(&key)
            {
                *stops = new_stops;
            }
        }
    }
}

fn parse_gradient_units(attr: Option<&str>) -> GradientUnits {
    match attr.map(str::trim) {
        Some("userSpaceOnUse") => GradientUnits::UserSpaceOnUse,
        _ => GradientUnits::ObjectBoundingBox,
    }
}

fn parse_spread_method(attr: Option<&str>) -> TileMode {
    match attr.map(str::trim) {
        Some("reflect") => TileMode::Mirror,
        Some("repeat") => TileMode::Repeat,
        _ => TileMode::Clamp,
    }
}

fn parse_gradient_stops(grad_node: &SvgNode) -> Vec<SvgGradientStop> {
    let mut stops = Vec::new();
    for ch in &grad_node.children {
        if ch.tag != "stop" {
            continue;
        }
        let offset = ch
            .attr("offset")
            .and_then(|s| {
                let t = s.trim();
                if let Some(p) = t.strip_suffix('%') {
                    p.trim().parse::<f32>().ok().map(|v| (v / 100.0).clamp(0.0, 1.0))
                } else {
                    t.parse::<f32>().ok().map(|v| v.clamp(0.0, 1.0))
                }
            })
            .unwrap_or(0.0);

        let mut color = Color::BLACK;
        let mut opacity = 1.0f32;

        if let Some(c) = ch
            .attr("stop-color")
            .and_then(|s| parse_color(s, Color::BLACK))
        {
            color = c;
        }
        if let Some(op) = ch.attr("stop-opacity").and_then(|s| s.trim().parse::<f32>().ok()) {
            if op.is_finite() {
                opacity = op.clamp(0.0, 1.0);
            }
        }
        if let Some(style_str) = ch.attr("style") {
            for (prop, val) in parse_inline_style_pairs(style_str) {
                if prop.eq_ignore_ascii_case("stop-color") {
                    if let Some(c) = parse_color(val, Color::BLACK) {
                        color = c;
                    }
                } else if prop.eq_ignore_ascii_case("stop-opacity") {
                    if let Ok(op) = val.trim().parse::<f32>() {
                        if op.is_finite() {
                            opacity = op.clamp(0.0, 1.0);
                        }
                    }
                }
            }
        }
        stops.push(SvgGradientStop {
            offset,
            color,
            opacity,
        });
    }
    stops
}

// ---------------------------------------------------------------------------
// SVG Style & Paint model
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum SvgPaint {
    None,
    Color(Color),
    CurrentColor,
    Url(String, Option<Color>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextAnchor {
    Start,
    Middle,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DominantBaseline {
    Auto,
    Middle,
    Central,
    Hanging,
}

#[derive(Clone, Debug)]
struct SvgStyle {
    fill: SvgPaint,
    fill_opacity: f32,
    fill_rule: PathFillType,
    stroke: SvgPaint,
    stroke_width: f32,
    stroke_opacity: f32,
    stroke_linecap: PaintCap,
    stroke_linejoin: PaintJoin,
    stroke_miterlimit: f32,
    stroke_dasharray: Option<Vec<f32>>,
    stroke_dashoffset: f32,
    color: Color,
    font_family: Vec<String>,
    font_size: f32,
    font_weight: u16,
    font_italic: bool,
    text_anchor: TextAnchor,
    dominant_baseline: DominantBaseline,
    direction: Direction,
    unicode_bidi: UnicodeBidi,
    marker_start: Option<String>,
    marker_mid: Option<String>,
    marker_end: Option<String>,
    visibility_hidden: bool,
}

impl SvgStyle {
    fn root(current_color: Color) -> Self {
        Self {
            fill: SvgPaint::Color(Color::BLACK),
            fill_opacity: 1.0,
            fill_rule: PathFillType::Winding,
            stroke: SvgPaint::None,
            stroke_width: 1.0,
            stroke_opacity: 1.0,
            stroke_linecap: PaintCap::Butt,
            stroke_linejoin: PaintJoin::Miter,
            stroke_miterlimit: 4.0,
            stroke_dasharray: None,
            stroke_dashoffset: 0.0,
            color: current_color,
            font_family: vec!["sans-serif".to_string()],
            font_size: 16.0,
            font_weight: 400,
            font_italic: false,
            text_anchor: TextAnchor::Start,
            dominant_baseline: DominantBaseline::Auto,
            direction: Direction::Ltr,
            unicode_bidi: UnicodeBidi::Normal,
            marker_start: None,
            marker_mid: None,
            marker_end: None,
            visibility_hidden: false,
        }
    }

    fn apply_node(
        &self,
        node: &SvgNode,
        ancestors: &[&SvgNode],
        css_rules: &[SvgCssRule],
        vp_diag: f32,
    ) -> (Self, f32, bool, Option<String>) {
        let mut next = self.clone();
        let mut opacity = 1.0f32;
        let mut display_none = false;
        let mut clip_path_id: Option<String> = None;

        // Pass 1: presentation attributes (excluding `style`).
        for (k, v) in &node.attrs {
            if k == "style" {
                continue;
            }
            apply_style_prop(
                k,
                v,
                &mut next,
                &mut opacity,
                &mut display_none,
                &mut clip_path_id,
                self.font_size,
                vp_diag,
            );
        }

        // Pass 2: matched embedded `<style>` CSS rules (sorted by specificity, then source order).
        if !css_rules.is_empty() {
            let mut matched: Vec<((u16, u16, u16), usize, &SvgCssRule)> = Vec::new();
            for rule in css_rules {
                let mut best_spec: Option<(u16, u16, u16)> = None;
                for sel in &rule.selectors {
                    if svg_selector_matches(sel, node, ancestors) {
                        best_spec = Some(match best_spec {
                            Some(prev) => prev.max(sel.specificity),
                            None => sel.specificity,
                        });
                    }
                }
                if let Some(spec) = best_spec {
                    matched.push((spec, rule.order, rule));
                }
            }
            if matched.len() > 1 {
                matched.sort_by_key(|&(spec, ord, _)| (spec, ord));
            }
            for (_, _, rule) in matched {
                for (prop, val) in &rule.decls {
                    apply_style_prop(
                        prop,
                        val,
                        &mut next,
                        &mut opacity,
                        &mut display_none,
                        &mut clip_path_id,
                        self.font_size,
                        vp_diag,
                    );
                }
            }
        }

        // Pass 3: inline `style="..."` overrides presentation attributes and `<style>` rules.
        if let Some(style_str) = node.attr("style") {
            for (prop, val) in parse_inline_style_pairs(style_str) {
                apply_style_prop(
                    prop,
                    val,
                    &mut next,
                    &mut opacity,
                    &mut display_none,
                    &mut clip_path_id,
                    self.font_size,
                    vp_diag,
                );
            }
        }

        (next, opacity, display_none, clip_path_id)
    }
}

fn parse_inline_style_pairs(style: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    for decl in style.split(';') {
        let trimmed = decl.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let mut val = v.trim();
            if let Some(stripped) = val.strip_suffix("!important") {
                val = stripped.trim();
            }
            if !key.is_empty() && !val.is_empty() {
                out.push((key, val));
            }
        }
    }
    out
}

fn parse_url_ref_id(val: &str) -> Option<String> {
    let s = val.trim();
    if s.len() >= 4 && s[..4].eq_ignore_ascii_case("url(") {
        let close = s.find(')')?;
        let inner = s[4..close]
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .trim();
        return inner.strip_prefix('#').map(|id| id.to_string());
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn apply_style_prop(
    prop: &str,
    raw_val: &str,
    style: &mut SvgStyle,
    opacity: &mut f32,
    display_none: &mut bool,
    clip_path_id: &mut Option<String>,
    parent_font_size: f32,
    vp_diag: f32,
) {
    let val = raw_val.trim();
    if val.is_empty() || val.eq_ignore_ascii_case("inherit") {
        return;
    }
    match prop {
        "display" => {
            if val.eq_ignore_ascii_case("none") {
                *display_none = true;
            } else {
                *display_none = false;
            }
        }
        "visibility" => {
            if val.eq_ignore_ascii_case("hidden") || val.eq_ignore_ascii_case("collapse") {
                style.visibility_hidden = true;
            } else if val.eq_ignore_ascii_case("visible") {
                style.visibility_hidden = false;
            }
        }
        "opacity" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    *opacity = v.clamp(0.0, 1.0);
                }
            }
        }
        "color" => {
            if let Some(c) = parse_color(val, style.color) {
                style.color = c;
            }
        }
        "fill" => {
            if let Some(p) = parse_svg_paint(val, style.color) {
                style.fill = p;
            }
        }
        "fill-opacity" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    style.fill_opacity = v.clamp(0.0, 1.0);
                }
            }
        }
        "fill-rule" => {
            if val.eq_ignore_ascii_case("evenodd") {
                style.fill_rule = PathFillType::EvenOdd;
            } else if val.eq_ignore_ascii_case("nonzero") {
                style.fill_rule = PathFillType::Winding;
            }
        }
        "stroke" => {
            if let Some(p) = parse_svg_paint(val, style.color) {
                style.stroke = p;
            }
        }
        "stroke-width" => {
            if let Some(w) = parse_length_with_basis(val, vp_diag, style.font_size) {
                style.stroke_width = w.max(0.0);
            }
        }
        "stroke-opacity" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() {
                    style.stroke_opacity = v.clamp(0.0, 1.0);
                }
            }
        }
        "stroke-linecap" => match val.to_ascii_lowercase().as_str() {
            "butt" => style.stroke_linecap = PaintCap::Butt,
            "round" => style.stroke_linecap = PaintCap::Round,
            "square" => style.stroke_linecap = PaintCap::Square,
            _ => {}
        },
        "stroke-linejoin" => match val.to_ascii_lowercase().as_str() {
            "miter" => style.stroke_linejoin = PaintJoin::Miter,
            "round" => style.stroke_linejoin = PaintJoin::Round,
            "bevel" => style.stroke_linejoin = PaintJoin::Bevel,
            _ => {}
        },
        "stroke-miterlimit" => {
            if let Ok(v) = val.parse::<f32>() {
                if v.is_finite() && v >= 1.0 {
                    style.stroke_miterlimit = v;
                }
            }
        }
        "stroke-dasharray" => {
            if val.eq_ignore_ascii_case("none") {
                style.stroke_dasharray = None;
            } else {
                let nums = parse_number_list(val);
                if !nums.is_empty() && nums.iter().all(|&n| n >= 0.0) {
                    style.stroke_dasharray = Some(nums);
                }
            }
        }
        "stroke-dashoffset" => {
            if let Some(v) = parse_length_with_basis(val, vp_diag, style.font_size) {
                style.stroke_dashoffset = v;
            }
        }
        "font-family" => {
            let fams: Vec<String> = val
                .split(',')
                .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !fams.is_empty() {
                style.font_family = fams;
            }
        }
        "font-size" => {
            if let Some(sz) = parse_length_with_basis(val, parent_font_size, parent_font_size) {
                if sz > 0.0 {
                    style.font_size = sz;
                }
            }
        }
        "font-weight" => {
            let low = val.to_ascii_lowercase();
            if low == "bold" || low == "bolder" {
                style.font_weight = 700;
            } else if low == "normal" || low == "lighter" {
                style.font_weight = 400;
            } else if let Ok(w) = low.parse::<u16>() {
                style.font_weight = w.clamp(100, 900);
            }
        }
        "font-style" => {
            let low = val.to_ascii_lowercase();
            style.font_italic = low == "italic" || low == "oblique";
        }
        "text-anchor" => match val.to_ascii_lowercase().as_str() {
            "start" => style.text_anchor = TextAnchor::Start,
            "middle" => style.text_anchor = TextAnchor::Middle,
            "end" => style.text_anchor = TextAnchor::End,
            _ => {}
        },
        "dominant-baseline" => match val.to_ascii_lowercase().as_str() {
            "middle" => style.dominant_baseline = DominantBaseline::Middle,
            "central" => style.dominant_baseline = DominantBaseline::Central,
            "hanging" | "text-top" | "text-before-edge" => {
                style.dominant_baseline = DominantBaseline::Hanging
            }
            "auto" | "alphabetic" | "baseline" => {
                style.dominant_baseline = DominantBaseline::Auto
            }
            _ => {}
        },
        "direction" => {
            if val.eq_ignore_ascii_case("rtl") {
                style.direction = Direction::Rtl;
            } else if val.eq_ignore_ascii_case("ltr") {
                style.direction = Direction::Ltr;
            }
        }
        "unicode-bidi" => match val.to_ascii_lowercase().as_str() {
            "bidi-override" => style.unicode_bidi = UnicodeBidi::BidiOverride,
            "isolate" => style.unicode_bidi = UnicodeBidi::Isolate,
            "isolate-override" => style.unicode_bidi = UnicodeBidi::IsolateOverride,
            "embed" => style.unicode_bidi = UnicodeBidi::Embed,
            "plaintext" => style.unicode_bidi = UnicodeBidi::Plaintext,
            "normal" => style.unicode_bidi = UnicodeBidi::Normal,
            _ => {}
        },
        "clip-path" => {
            if val.eq_ignore_ascii_case("none") {
                *clip_path_id = None;
            } else if let Some(id) = parse_url_ref_id(val) {
                *clip_path_id = Some(id);
            }
        }
        "marker-start" => {
            style.marker_start = if val.eq_ignore_ascii_case("none") {
                None
            } else {
                parse_url_ref_id(val)
            };
        }
        "marker-mid" => {
            style.marker_mid = if val.eq_ignore_ascii_case("none") {
                None
            } else {
                parse_url_ref_id(val)
            };
        }
        "marker-end" => {
            style.marker_end = if val.eq_ignore_ascii_case("none") {
                None
            } else {
                parse_url_ref_id(val)
            };
        }
        "marker" => {
            let m = if val.eq_ignore_ascii_case("none") {
                None
            } else {
                parse_url_ref_id(val)
            };
            style.marker_start = m.clone();
            style.marker_mid = m.clone();
            style.marker_end = m;
        }
        _ => {}
    }
}

fn parse_svg_paint(val: &str, current_color: Color) -> Option<SvgPaint> {
    let s = val.trim();
    if s.eq_ignore_ascii_case("none") {
        return Some(SvgPaint::None);
    }
    if s.eq_ignore_ascii_case("currentcolor") {
        return Some(SvgPaint::CurrentColor);
    }
    if s.len() >= 4 && s[..4].eq_ignore_ascii_case("url(") {
        if let Some(close) = s.find(')') {
            let inner = s[4..close]
                .trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .trim();
            if let Some(id) = inner.strip_prefix('#') {
                let fallback_str = s[close + 1..].trim();
                let fallback = if !fallback_str.is_empty()
                    && !fallback_str.eq_ignore_ascii_case("none")
                {
                    parse_color(fallback_str, current_color)
                } else {
                    None
                };
                return Some(SvgPaint::Url(id.to_string(), fallback));
            }
        }
        return None;
    }
    parse_color(s, current_color).map(SvgPaint::Color)
}

// ---------------------------------------------------------------------------
// Skia Vector Renderer
// ---------------------------------------------------------------------------

struct RenderCtx<'a> {
    svg: &'a ParsedSvg,
    fonts: &'a FontRegistry,
    images: Option<&'a HashMap<String, String>>,
    viewport_w: f32,
    viewport_h: f32,
    viewport_diag: f32,
}

/// Renders a parsed SVG directly onto a Skia PDF `Canvas` as crisp vector geometry.
pub fn render_svg(
    canvas: &Canvas,
    svg: &ParsedSvg,
    dst: Rect,
    current_color: Color,
    fonts: &FontRegistry,
) {
    render_svg_with_images(canvas, svg, dst, current_color, fonts, None);
}

/// Renders a parsed SVG onto a Skia PDF `Canvas`, resolving `<image href="...">`
/// against both data URIs and pre-fetched external `images`.
pub fn render_svg_with_images(
    canvas: &Canvas,
    svg: &ParsedSvg,
    dst: Rect,
    current_color: Color,
    fonts: &FontRegistry,
    images: Option<&HashMap<String, String>>,
) {
    if dst.width() <= 0.0 || dst.height() <= 0.0 {
        return;
    }

    canvas.save();
    canvas.clip_rect(dst, ClipOp::Intersect, true);

    let (vp_w, vp_h) = if let Some((vx, vy, vw, vh)) = svg.view_box {
        apply_viewbox_transform(canvas, (vx, vy, vw, vh), dst, &svg.preserve_aspect_ratio);
        (vw, vh)
    } else if let (Some(iw), Some(ih)) = (
        svg.width.filter(|&w| w.is_finite() && w > 0.0),
        svg.height.filter(|&h| h.is_finite() && h > 0.0),
    ) {
        canvas.translate((dst.left, dst.top));
        canvas.scale((dst.width() / iw, dst.height() / ih));
        (iw, ih)
    } else {
        canvas.translate((dst.left, dst.top));
        (dst.width(), dst.height())
    };

    let vp_diag = ((vp_w * vp_w + vp_h * vp_h) * 0.5).sqrt().max(1.0);
    let ctx = RenderCtx {
        svg,
        fonts,
        images,
        viewport_w: vp_w,
        viewport_h: vp_h,
        viewport_diag: vp_diag,
    };

    let base_style = SvgStyle::root(current_color);
    let mut ancestors: Vec<&SvgNode> = Vec::with_capacity(16);
    let (root_style, root_opacity, root_display_none, root_clip) =
        base_style.apply_node(&svg.root, &ancestors, &svg.css_rules, vp_diag);
    if !root_display_none && root_opacity > 0.001 {
        let need_layer = root_opacity < 0.999;
        if need_layer {
            canvas.save_layer_alpha_f(None, root_opacity);
        }
        if let Some(ref cid) = root_clip {
            apply_clip_path(canvas, cid, &svg.root, &root_style, &ctx, 0);
        }
        ancestors.push(&svg.root);
        for child in &svg.root.children {
            render_node(canvas, child, &root_style, &ctx, &mut ancestors, 0, 0);
        }
        if need_layer {
            canvas.restore();
        }
    }

    canvas.restore();
}

fn apply_viewbox_transform(
    canvas: &Canvas,
    view_box: (f32, f32, f32, f32),
    dst: Rect,
    preserve_aspect_ratio: &str,
) {
    let (vx, vy, vw, vh) = view_box;
    if vw <= 0.0 || vh <= 0.0 {
        return;
    }

    let mut tokens = preserve_aspect_ratio.split_ascii_whitespace();
    let mut align = tokens.next().unwrap_or("xMidYMid");
    if align.eq_ignore_ascii_case("defer") {
        align = tokens.next().unwrap_or("xMidYMid");
    }
    let meet_or_slice = tokens.next().unwrap_or("meet");

    if align.eq_ignore_ascii_case("none") {
        let sx = dst.width() / vw;
        let sy = dst.height() / vh;
        let tx = dst.left - vx * sx;
        let ty = dst.top - vy * sy;
        canvas.translate((tx, ty));
        canvas.scale((sx, sy));
        return;
    }

    let is_slice = meet_or_slice.eq_ignore_ascii_case("slice");
    let sx_fit = dst.width() / vw;
    let sy_fit = dst.height() / vh;
    let scale = if is_slice {
        sx_fit.max(sy_fit)
    } else {
        sx_fit.min(sy_fit)
    };

    let (ax, ay) = parse_par_alignment(align);
    let extra_x = dst.width() - vw * scale;
    let extra_y = dst.height() - vh * scale;
    let tx = dst.left + extra_x * ax - vx * scale;
    let ty = dst.top + extra_y * ay - vy * scale;

    canvas.translate((tx, ty));
    canvas.scale((scale, scale));
}

fn parse_par_alignment(align: &str) -> (f32, f32) {
    let ax = if align.starts_with("xMin") {
        0.0
    } else if align.starts_with("xMax") {
        1.0
    } else {
        0.5
    };
    let ay = if align.ends_with("YMin") {
        0.0
    } else if align.ends_with("YMax") {
        1.0
    } else {
        0.5
    };
    (ax, ay)
}

fn render_node<'a>(
    canvas: &Canvas,
    node: &'a SvgNode,
    parent_style: &SvgStyle,
    ctx: &RenderCtx<'a>,
    ancestors: &mut Vec<&'a SvgNode>,
    depth: usize,
    use_depth: usize,
) {
    if depth >= MAX_SVG_DEPTH {
        return;
    }
    match node.tag.as_str() {
        "#text" | "defs" | "linearGradient" | "radialGradient" | "stop" | "title" | "desc"
        | "metadata" | "style" | "script" | "clipPath" | "mask" | "filter" | "symbol"
        | "marker" | "pattern" => return,
        _ => {}
    }

    let (style, opacity, display_none, clip_path_id) =
        parent_style.apply_node(node, ancestors, &ctx.svg.css_rules, ctx.viewport_diag);
    if display_none || opacity <= 0.001 {
        return;
    }

    let transform = node.attr("transform").map(parse_svg_transform);
    let need_layer = opacity < 0.999;
    let need_save = (transform.is_some() || clip_path_id.is_some()) && !need_layer;

    if need_layer {
        canvas.save_layer_alpha_f(None, opacity);
    } else if need_save {
        canvas.save();
    }

    if let Some(m) = transform {
        canvas.concat(&m);
    }

    if let Some(ref cid) = clip_path_id {
        apply_clip_path(canvas, cid, node, &style, ctx, use_depth);
    }

    let has_markers =
        style.marker_start.is_some() || style.marker_mid.is_some() || style.marker_end.is_some();

    match node.tag.as_str() {
        "g" | "a" => {
            ancestors.push(node);
            for ch in &node.children {
                render_node(canvas, ch, &style, ctx, ancestors, depth + 1, use_depth);
            }
            ancestors.pop();
        }
        "svg" => {
            render_nested_svg(canvas, node, &style, ctx, ancestors, depth + 1, use_depth);
        }
        "use" => {
            if use_depth < MAX_USE_DEPTH {
                render_use_node(canvas, node, &style, ctx, ancestors, depth + 1, use_depth + 1);
            }
        }
        "image" => {
            if !style.visibility_hidden {
                render_image_node(canvas, node, &style, ctx);
            }
        }
        "rect" => {
            if !style.visibility_hidden {
                if let Some(path) = build_rect_path(node, &style, ctx) {
                    paint_path(canvas, &path, &style, ctx);
                }
            }
        }
        "circle" => {
            if !style.visibility_hidden {
                if let Some(path) = build_circle_path(node, &style, ctx) {
                    paint_path(canvas, &path, &style, ctx);
                }
            }
        }
        "ellipse" => {
            if !style.visibility_hidden {
                if let Some(path) = build_ellipse_path(node, &style, ctx) {
                    paint_path(canvas, &path, &style, ctx);
                }
            }
        }
        "line" => {
            if !style.visibility_hidden {
                if let Some((path, verts)) = build_line_path_and_verts(node, &style, ctx) {
                    paint_path(canvas, &path, &style, ctx);
                    if has_markers {
                        render_markers(canvas, &verts, &style, ctx, ancestors, depth + 1, use_depth);
                    }
                }
            }
        }
        "polyline" => {
            if !style.visibility_hidden {
                if let Some((path, verts)) = build_poly_path_and_verts(node, false, style.fill_rule) {
                    paint_path(canvas, &path, &style, ctx);
                    if has_markers {
                        render_markers(canvas, &verts, &style, ctx, ancestors, depth + 1, use_depth);
                    }
                }
            }
        }
        "polygon" => {
            if !style.visibility_hidden {
                if let Some((path, verts)) = build_poly_path_and_verts(node, true, style.fill_rule) {
                    paint_path(canvas, &path, &style, ctx);
                    if has_markers {
                        render_markers(canvas, &verts, &style, ctx, ancestors, depth + 1, use_depth);
                    }
                }
            }
        }
        "path" => {
            if !style.visibility_hidden {
                if let Some(d) = node.attr("d") {
                    let mut verts = Vec::new();
                    let path = parse_path_data_inner(
                        d,
                        style.fill_rule,
                        if has_markers { Some(&mut verts) } else { None },
                    );
                    if !path.is_empty() {
                        paint_path(canvas, &path, &style, ctx);
                        if has_markers && !verts.is_empty() {
                            render_markers(
                                canvas,
                                &verts,
                                &style,
                                ctx,
                                ancestors,
                                depth + 1,
                                use_depth,
                            );
                        }
                    }
                }
            }
        }
        "text" => {
            if !style.visibility_hidden {
                render_text_node(canvas, node, &style, ctx, ancestors);
            }
        }
        _ => {
            ancestors.push(node);
            for ch in &node.children {
                render_node(canvas, ch, &style, ctx, ancestors, depth + 1, use_depth);
            }
            ancestors.pop();
        }
    }

    if need_layer || need_save {
        canvas.restore();
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_use_node<'a>(
    canvas: &Canvas,
    node: &'a SvgNode,
    style: &SvgStyle,
    ctx: &RenderCtx<'a>,
    ancestors: &mut Vec<&'a SvgNode>,
    depth: usize,
    use_depth: usize,
) {
    let Some(href) = node
        .attr("href")
        .or_else(|| node.attr("xlink:href"))
        .and_then(|s| s.trim().strip_prefix('#'))
    else {
        return;
    };
    let Some(target) = ctx.svg.get_by_id(href) else {
        return;
    };
    let x = node
        .attr("x")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let y = node
        .attr("y")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);

    canvas.save();
    if x != 0.0 || y != 0.0 {
        canvas.translate((x, y));
    }

    if target.tag == "symbol" || target.tag == "svg" {
        let vb = target.attr("viewBox").and_then(parse_view_box);
        let w = node
            .attr("width")
            .or_else(|| target.attr("width"))
            .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
            .or_else(|| vb.map(|v| v.2))
            .unwrap_or(ctx.viewport_w);
        let h = node
            .attr("height")
            .or_else(|| target.attr("height"))
            .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
            .or_else(|| vb.map(|v| v.3))
            .unwrap_or(ctx.viewport_h);
        if w > 0.0 && h > 0.0 {
            let dst = Rect::from_xywh(0.0, 0.0, w, h);
            canvas.clip_rect(dst, ClipOp::Intersect, true);
            let (child_w, child_h) = if let Some(vb) = vb {
                let par = target.attr("preserveAspectRatio").unwrap_or("xMidYMid meet");
                apply_viewbox_transform(canvas, vb, dst, par);
                (vb.2, vb.3)
            } else {
                (w, h)
            };
            let sub_ctx = RenderCtx {
                svg: ctx.svg,
                fonts: ctx.fonts,
                images: ctx.images,
                viewport_w: child_w,
                viewport_h: child_h,
                viewport_diag: ((child_w * child_w + child_h * child_h) * 0.5)
                    .sqrt()
                    .max(1.0),
            };
            ancestors.push(target);
            for ch in &target.children {
                render_node(canvas, ch, style, &sub_ctx, ancestors, depth, use_depth);
            }
            ancestors.pop();
        }
    } else {
        render_node(canvas, target, style, ctx, ancestors, depth, use_depth);
    }

    canvas.restore();
}

#[inline(never)]
fn render_image_node(canvas: &Canvas, node: &SvgNode, style: &SvgStyle, ctx: &RenderCtx<'_>) {
    let Some(href) = node
        .attr("href")
        .or_else(|| node.attr("xlink:href"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return;
    };
    let x = node
        .attr("x")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let y = node
        .attr("y")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);
    let w = node
        .attr("width")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let h = node
        .attr("height")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let dst = Rect::from_xywh(x, y, w, h);

    if let Some(svg_xml) = decode_svg_data_uri(href) {
        if let Some(sub_svg) = parse_svg(&svg_xml) {
            render_svg_with_images(canvas, &sub_svg, dst, style.color, ctx.fonts, ctx.images);
        }
        return;
    }

    let bytes = if let Some(rest) = href.strip_prefix("data:") {
        rest.split_once(";base64,")
            .and_then(|(_, b64)| decode_base64_tolerant(b64))
    } else if let Some(b64) = ctx.images.and_then(|m| m.get(href)) {
        decode_base64_tolerant(b64)
    } else {
        None
    };

    let Some(bytes) = bytes else {
        return;
    };

    if looks_like_svg_bytes(&bytes) {
        if let Ok(xml) = std::str::from_utf8(&bytes) {
            if let Some(sub_svg) = parse_svg(xml) {
                render_svg_with_images(canvas, &sub_svg, dst, style.color, ctx.fonts, ctx.images);
            }
        }
        return;
    }

    if let Some(decoded) = crate::layout::decode_image_bytes(&bytes) {
        let par = node.attr("preserveAspectRatio").unwrap_or("xMidYMid meet");
        canvas.save();
        canvas.clip_rect(dst, ClipOp::Intersect, true);
        apply_viewbox_transform(
            canvas,
            (0.0, 0.0, decoded.natural_width, decoded.natural_height),
            dst,
            par,
        );
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        canvas.draw_image_rect_with_sampling_options(
            &decoded.image,
            None,
            Rect::from_xywh(0.0, 0.0, decoded.natural_width, decoded.natural_height),
            SamplingOptions::default(),
            &paint,
        );
        canvas.restore();
    }
}

fn build_shape_path_for_clip(
    node: &SvgNode,
    style: &SvgStyle,
    ctx: &RenderCtx<'_>,
    use_depth: usize,
) -> Option<Path> {
    let mut path = match node.tag.as_str() {
        "rect" => build_rect_path(node, style, ctx),
        "circle" => build_circle_path(node, style, ctx),
        "ellipse" => build_ellipse_path(node, style, ctx),
        "polygon" => build_poly_path(node, true, style.fill_rule),
        "polyline" => build_poly_path(node, false, style.fill_rule),
        "path" => node.attr("d").map(|d| parse_path_data(d, style.fill_rule)),
        "use" if use_depth < MAX_USE_DEPTH => {
            let href = node
                .attr("href")
                .or_else(|| node.attr("xlink:href"))
                .and_then(|s| s.trim().strip_prefix('#'))?;
            let target = ctx.svg.get_by_id(href)?;
            let mut p = build_shape_path_for_clip(target, style, ctx, use_depth + 1)?;
            let x = node
                .attr("x")
                .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
                .unwrap_or(0.0);
            let y = node
                .attr("y")
                .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
                .unwrap_or(0.0);
            if x != 0.0 || y != 0.0 {
                p = p.make_transform(&Matrix::translate((x, y)));
            }
            Some(p)
        }
        _ => None,
    }?;
    if let Some(tf) = node.attr("transform") {
        path = path.make_transform(&parse_svg_transform(tf));
    }
    Some(path)
}

fn estimate_node_bounds(node: &SvgNode, style: &SvgStyle, ctx: &RenderCtx<'_>) -> Option<Rect> {
    if let Some(p) = build_shape_path_for_clip(node, style, ctx, 0) {
        let b = *p.bounds();
        if !b.is_empty() {
            return Some(b);
        }
    }
    if node.tag == "image" {
        let x = node
            .attr("x")
            .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
            .unwrap_or(0.0);
        let y = node
            .attr("y")
            .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
            .unwrap_or(0.0);
        let w = node
            .attr("width")
            .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))?;
        let h = node
            .attr("height")
            .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))?;
        return Some(Rect::from_xywh(x, y, w, h));
    }
    let mut union: Option<Rect> = None;
    for ch in &node.children {
        if let Some(cb) = estimate_node_bounds(ch, style, ctx) {
            union = Some(match union {
                None => cb,
                Some(u) => Rect::from_ltrb(
                    u.left.min(cb.left),
                    u.top.min(cb.top),
                    u.right.max(cb.right),
                    u.bottom.max(cb.bottom),
                ),
            });
        }
    }
    union
}

#[inline(never)]
fn apply_clip_path(
    canvas: &Canvas,
    clip_id: &str,
    target_node: &SvgNode,
    style: &SvgStyle,
    ctx: &RenderCtx<'_>,
    use_depth: usize,
) {
    let Some(cp_node) = ctx.svg.get_by_id(clip_id) else {
        return;
    };
    if cp_node.tag != "clipPath" {
        return;
    }
    let mut pb = PathBuilder::new();
    for ch in &cp_node.children {
        if let Some(sub_p) = build_shape_path_for_clip(ch, style, ctx, use_depth) {
            pb.add_path(&sub_p);
        }
    }
    let mut combined = pb.detach();
    if combined.is_empty() {
        return;
    }
    if let Some(tf) = cp_node.attr("transform") {
        combined = combined.make_transform(&parse_svg_transform(tf));
    }
    let is_obb = cp_node
        .attr("clipPathUnits")
        .is_some_and(|u| u.trim().eq_ignore_ascii_case("objectBoundingBox"));
    if is_obb {
        if let Some(bbox) = estimate_node_bounds(target_node, style, ctx) {
            let m = Matrix::translate((bbox.left, bbox.top))
                * Matrix::scale((bbox.width().max(1e-4), bbox.height().max(1e-4)));
            combined = combined.make_transform(&m);
        }
    }
    canvas.clip_path(&combined, ClipOp::Intersect, true);
}

#[derive(Clone, Copy)]
struct MarkerVertex {
    pt: Point,
    in_angle: Option<f32>,
    out_angle: Option<f32>,
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_markers<'a>(
    canvas: &Canvas,
    verts: &[MarkerVertex],
    style: &SvgStyle,
    ctx: &RenderCtx<'a>,
    ancestors: &mut Vec<&'a SvgNode>,
    depth: usize,
    use_depth: usize,
) {
    if verts.is_empty() || use_depth >= MAX_USE_DEPTH {
        return;
    }
    let last_idx = verts.len() - 1;
    for (idx, v) in verts.iter().enumerate() {
        let (marker_id, is_start) = if idx == 0 {
            (style.marker_start.as_deref(), true)
        } else if idx == last_idx {
            (style.marker_end.as_deref(), false)
        } else {
            (style.marker_mid.as_deref(), false)
        };
        let Some(mid) = marker_id else {
            continue;
        };
        let Some(mnode) = ctx.svg.get_by_id(mid) else {
            continue;
        };
        if mnode.tag != "marker" {
            continue;
        }
        let auto_rad = match (v.in_angle, v.out_angle) {
            (Some(a), Some(b)) => {
                let (sa, ca) = a.sin_cos();
                let (sb, cb) = b.sin_cos();
                (sa + sb).atan2(ca + cb)
            }
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => 0.0,
        };
        let orient_attr = mnode.attr("orient").map(str::trim).unwrap_or("0");
        let angle_deg = if orient_attr.eq_ignore_ascii_case("auto") {
            auto_rad.to_degrees()
        } else if orient_attr.eq_ignore_ascii_case("auto-start-reverse") {
            auto_rad.to_degrees() + if is_start { 180.0 } else { 0.0 }
        } else {
            orient_attr
                .trim_end_matches("deg")
                .trim()
                .parse::<f32>()
                .unwrap_or(0.0)
        };

        let unit_scale = if mnode
            .attr("markerUnits")
            .is_some_and(|u| u.trim().eq_ignore_ascii_case("userSpaceOnUse"))
        {
            1.0
        } else {
            style.stroke_width.max(0.001)
        };
        let mw = mnode
            .attr("markerWidth")
            .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
            .unwrap_or(3.0);
        let mh = mnode
            .attr("markerHeight")
            .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
            .unwrap_or(3.0);
        let ref_x = mnode
            .attr("refX")
            .and_then(|v| parse_length_with_basis(v, mw, style.font_size))
            .unwrap_or(0.0);
        let ref_y = mnode
            .attr("refY")
            .and_then(|v| parse_length_with_basis(v, mh, style.font_size))
            .unwrap_or(0.0);

        canvas.save();
        canvas.translate((v.pt.x, v.pt.y));
        if angle_deg.abs() > 1e-4 {
            canvas.rotate(angle_deg, None);
        }
        let dst = Rect::from_xywh(0.0, 0.0, mw * unit_scale, mh * unit_scale);
        let (child_w, child_h) = if let Some(vb) = mnode.attr("viewBox").and_then(parse_view_box) {
            let par = mnode.attr("preserveAspectRatio").unwrap_or("xMidYMid meet");
            let sx = dst.width() / vb.2;
            let sy = dst.height() / vb.3;
            let s = sx.min(sy);
            canvas.translate((-ref_x * s, -ref_y * s));
            apply_viewbox_transform(canvas, vb, dst, par);
            (vb.2, vb.3)
        } else {
            canvas.scale((unit_scale, unit_scale));
            canvas.translate((-ref_x, -ref_y));
            (mw, mh)
        };

        let mut marker_style = style.clone();
        marker_style.marker_start = None;
        marker_style.marker_mid = None;
        marker_style.marker_end = None;
        let sub_ctx = RenderCtx {
            svg: ctx.svg,
            fonts: ctx.fonts,
            images: ctx.images,
            viewport_w: child_w,
            viewport_h: child_h,
            viewport_diag: ((child_w * child_w + child_h * child_h) * 0.5)
                .sqrt()
                .max(1.0),
        };
        ancestors.push(mnode);
        for ch in &mnode.children {
            render_node(canvas, ch, &marker_style, &sub_ctx, ancestors, depth, use_depth + 1);
        }
        ancestors.pop();
        canvas.restore();
    }
}

#[allow(clippy::too_many_arguments)]
fn render_nested_svg<'a>(
    canvas: &Canvas,
    node: &'a SvgNode,
    style: &SvgStyle,
    ctx: &RenderCtx<'a>,
    ancestors: &mut Vec<&'a SvgNode>,
    depth: usize,
    use_depth: usize,
) {
    let x = node
        .attr("x")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let y = node
        .attr("y")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);
    let w = node
        .attr("width")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .unwrap_or(ctx.viewport_w);
    let h = node
        .attr("height")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .unwrap_or(ctx.viewport_h);
    if w <= 0.0 || h <= 0.0 {
        return;
    }

    let dst = Rect::from_xywh(x, y, w, h);
    canvas.save();
    canvas.clip_rect(dst, ClipOp::Intersect, true);
    let (child_w, child_h) = if let Some(vb) = node.attr("viewBox").and_then(parse_view_box) {
        let par = node.attr("preserveAspectRatio").unwrap_or("xMidYMid meet");
        apply_viewbox_transform(canvas, vb, dst, par);
        (vb.2, vb.3)
    } else {
        canvas.translate((x, y));
        (w, h)
    };

    let sub_ctx = RenderCtx {
        svg: ctx.svg,
        fonts: ctx.fonts,
        images: ctx.images,
        viewport_w: child_w,
        viewport_h: child_h,
        viewport_diag: ((child_w * child_w + child_h * child_h) * 0.5)
            .sqrt()
            .max(1.0),
    };
    ancestors.push(node);
    for ch in &node.children {
        render_node(canvas, ch, style, &sub_ctx, ancestors, depth, use_depth);
    }
    ancestors.pop();
    canvas.restore();
}

// ---------------------------------------------------------------------------
// Shape builders
// ---------------------------------------------------------------------------

fn build_rect_path(node: &SvgNode, style: &SvgStyle, ctx: &RenderCtx<'_>) -> Option<Path> {
    let x = node
        .attr("x")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let y = node
        .attr("y")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);
    let w = node
        .attr("width")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))?;
    let h = node
        .attr("height")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))?;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }

    let rx_opt = node
        .attr("rx")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .filter(|&v| v >= 0.0);
    let ry_opt = node
        .attr("ry")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .filter(|&v| v >= 0.0);
    let (rx, ry) = match (rx_opt, ry_opt) {
        (Some(a), Some(b)) => (a.min(w * 0.5), b.min(h * 0.5)),
        (Some(a), None) => (a.min(w * 0.5), a.min(h * 0.5)),
        (None, Some(b)) => (b.min(w * 0.5), b.min(h * 0.5)),
        (None, None) => (0.0, 0.0),
    };

    let rect = Rect::from_xywh(x, y, w, h);
    let mut pb = PathBuilder::new_with_fill_type(style.fill_rule);
    if rx > 0.0 || ry > 0.0 {
        pb.add_rrect(RRect::new_rect_xy(rect, rx, ry), None, None);
    } else {
        pb.add_rect(rect, None, None);
    }
    Some(pb.detach())
}

fn build_circle_path(node: &SvgNode, style: &SvgStyle, ctx: &RenderCtx<'_>) -> Option<Path> {
    let cx = node
        .attr("cx")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let cy = node
        .attr("cy")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);
    let r = node
        .attr("r")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_diag, style.font_size))?;
    if r <= 0.0 {
        return None;
    }
    let mut pb = PathBuilder::new_with_fill_type(style.fill_rule);
    pb.add_circle((cx, cy), r, None);
    Some(pb.detach())
}

fn build_ellipse_path(node: &SvgNode, style: &SvgStyle, ctx: &RenderCtx<'_>) -> Option<Path> {
    let cx = node
        .attr("cx")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let cy = node
        .attr("cy")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);
    let rx = node
        .attr("rx")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))?;
    let ry = node
        .attr("ry")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))?;
    if rx <= 0.0 || ry <= 0.0 {
        return None;
    }
    let mut pb = PathBuilder::new_with_fill_type(style.fill_rule);
    pb.add_oval(
        Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0),
        None,
        None,
    );
    Some(pb.detach())
}

fn build_line_path_and_verts(
    node: &SvgNode,
    style: &SvgStyle,
    ctx: &RenderCtx<'_>,
) -> Option<(Path, Vec<MarkerVertex>)> {
    let x1 = node
        .attr("x1")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let y1 = node
        .attr("y1")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);
    let x2 = node
        .attr("x2")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let y2 = node
        .attr("y2")
        .and_then(|v| parse_length_with_basis(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);
    let mut pb = PathBuilder::new_with_fill_type(style.fill_rule);
    pb.move_to((x1, y1));
    pb.line_to((x2, y2));
    let ang = (y2 - y1).atan2(x2 - x1);
    let verts = vec![
        MarkerVertex {
            pt: Point::new(x1, y1),
            in_angle: None,
            out_angle: Some(ang),
        },
        MarkerVertex {
            pt: Point::new(x2, y2),
            in_angle: Some(ang),
            out_angle: None,
        },
    ];
    Some((pb.detach(), verts))
}

fn build_poly_path(node: &SvgNode, close: bool, fill_rule: PathFillType) -> Option<Path> {
    build_poly_path_and_verts(node, close, fill_rule).map(|(p, _)| p)
}

fn build_poly_path_and_verts(
    node: &SvgNode,
    close: bool,
    fill_rule: PathFillType,
) -> Option<(Path, Vec<MarkerVertex>)> {
    let pts_str = node.attr("points")?;
    let nums = parse_number_list(pts_str);
    if nums.len() < 4 {
        return None;
    }
    let mut pb = PathBuilder::new_with_fill_type(fill_rule);
    let mut pts = Vec::with_capacity(nums.len() / 2);
    pb.move_to((nums[0], nums[1]));
    pts.push(Point::new(nums[0], nums[1]));
    let mut i = 2;
    while i + 1 < nums.len() {
        pb.line_to((nums[i], nums[i + 1]));
        pts.push(Point::new(nums[i], nums[i + 1]));
        i += 2;
    }
    if close {
        pb.close();
    }
    let n = pts.len();
    let mut verts = Vec::with_capacity(n + usize::from(close));
    for idx in 0..n {
        let in_a = if idx > 0 {
            Some((pts[idx].y - pts[idx - 1].y).atan2(pts[idx].x - pts[idx - 1].x))
        } else {
            None
        };
        let out_a = if idx + 1 < n {
            Some((pts[idx + 1].y - pts[idx].y).atan2(pts[idx + 1].x - pts[idx].x))
        } else if close {
            Some((pts[0].y - pts[idx].y).atan2(pts[0].x - pts[idx].x))
        } else {
            None
        };
        verts.push(MarkerVertex {
            pt: pts[idx],
            in_angle: in_a,
            out_angle: out_a,
        });
    }
    if close && n > 1 {
        let ang = (pts[0].y - pts[n - 1].y).atan2(pts[0].x - pts[n - 1].x);
        verts.push(MarkerVertex {
            pt: pts[0],
            in_angle: Some(ang),
            out_angle: None,
        });
    }
    Some((pb.detach(), verts))
}

// ---------------------------------------------------------------------------
// Path `d` parser (full SVG 1.1 / 2.0 path grammar)
// ---------------------------------------------------------------------------

struct NumCursor<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> NumCursor<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn skip_sep(&mut self) {
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_whitespace() || b == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek_byte(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn next_f32(&mut self) -> Option<f32> {
        self.skip_sep();
        if self.pos >= self.bytes.len() {
            return None;
        }
        let start = self.pos;
        if matches!(self.bytes[self.pos], b'+' | b'-') {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            saw_digit = true;
            self.pos += 1;
        }
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
            self.pos += 1;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                saw_digit = true;
                self.pos += 1;
            }
        }
        if !saw_digit {
            self.pos = start;
            return None;
        }
        // Optional exponent (e.g. `1e-3`, `.5e+2`).
        if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'e' | b'E') {
            let exp_save = self.pos;
            self.pos += 1;
            if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'+' | b'-') {
                self.pos += 1;
            }
            let exp_digits_start = self.pos;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
            if self.pos == exp_digits_start {
                self.pos = exp_save;
            }
        }
        let v = self.src[start..self.pos].parse::<f32>().ok()?;
        if v.is_finite() {
            Some(v)
        } else {
            None
        }
    }

    /// Reads a compact SVG arc flag (`'0'` or `'1'`), which may have no separator
    /// before or after it (e.g., `a5 5 0 0110 0`).
    fn next_flag(&mut self) -> Option<bool> {
        self.skip_sep();
        match self.peek_byte()? {
            b'0' => {
                self.pos += 1;
                Some(false)
            }
            b'1' => {
                self.pos += 1;
                Some(true)
            }
            _ => None,
        }
    }
}

/// Parses an SVG `<path d="...">` string into a Skia `Path`.
pub fn parse_path_data(d: &str, fill_type: PathFillType) -> Path {
    parse_path_data_inner(d, fill_type, None)
}

fn push_seg_vertex(verts: &mut Option<&mut Vec<MarkerVertex>>, from: Point, to: Point, out_a: f32, in_a: f32) {
    if let Some(v) = verts.as_deref_mut() {
        if let Some(last) = v.last_mut() {
            if last.out_angle.is_none() {
                last.out_angle = Some(out_a);
            }
        } else {
            v.push(MarkerVertex {
                pt: from,
                in_angle: None,
                out_angle: Some(out_a),
            });
        }
        v.push(MarkerVertex {
            pt: to,
            in_angle: Some(in_a),
            out_angle: None,
        });
    }
}

fn parse_path_data_inner(
    d: &str,
    fill_type: PathFillType,
    mut verts: Option<&mut Vec<MarkerVertex>>,
) -> Path {
    let mut pb = PathBuilder::new_with_fill_type(fill_type);
    let mut cur = NumCursor::new(d);

    let mut pt = Point::new(0.0, 0.0);
    let mut subpath_start = Point::new(0.0, 0.0);
    let mut last_ctrl = Point::new(0.0, 0.0);
    let mut prev_cmd: u8 = 0;
    let mut cmd: u8 = 0;

    loop {
        cur.skip_sep();
        let Some(b) = cur.peek_byte() else {
            break;
        };
        if b.is_ascii_alphabetic() {
            cmd = b;
            cur.pos += 1;
        } else if cmd == 0 {
            break;
        }

        match cmd {
            b'M' | b'm' => {
                let rel = cmd == b'm';
                let Some(x) = cur.next_f32() else { break };
                let Some(y) = cur.next_f32() else { break };
                let nx = if rel { pt.x + x } else { x };
                let ny = if rel { pt.y + y } else { y };
                pt = Point::new(nx, ny);
                subpath_start = pt;
                pb.move_to(pt);
                if let Some(v) = verts.as_deref_mut() {
                    v.push(MarkerVertex {
                        pt,
                        in_angle: None,
                        out_angle: None,
                    });
                }
                prev_cmd = cmd;
                // Per SVG spec, subsequent coordinate pairs after M/m are implicit L/l.
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let rel = cmd == b'l';
                let Some(x) = cur.next_f32() else { break };
                let Some(y) = cur.next_f32() else { break };
                let prev = pt;
                pt = if rel {
                    Point::new(pt.x + x, pt.y + y)
                } else {
                    Point::new(x, y)
                };
                pb.line_to(pt);
                let ang = (pt.y - prev.y).atan2(pt.x - prev.x);
                push_seg_vertex(&mut verts, prev, pt, ang, ang);
                prev_cmd = cmd;
            }
            b'H' | b'h' => {
                let rel = cmd == b'h';
                let Some(x) = cur.next_f32() else { break };
                let prev = pt;
                pt.x = if rel { pt.x + x } else { x };
                pb.line_to(pt);
                let ang = (pt.y - prev.y).atan2(pt.x - prev.x);
                push_seg_vertex(&mut verts, prev, pt, ang, ang);
                prev_cmd = cmd;
            }
            b'V' | b'v' => {
                let rel = cmd == b'v';
                let Some(y) = cur.next_f32() else { break };
                let prev = pt;
                pt.y = if rel { pt.y + y } else { y };
                pb.line_to(pt);
                let ang = (pt.y - prev.y).atan2(pt.x - prev.x);
                push_seg_vertex(&mut verts, prev, pt, ang, ang);
                prev_cmd = cmd;
            }
            b'C' | b'c' => {
                let rel = cmd == b'c';
                let Some(x1) = cur.next_f32() else { break };
                let Some(y1) = cur.next_f32() else { break };
                let Some(x2) = cur.next_f32() else { break };
                let Some(y2) = cur.next_f32() else { break };
                let Some(x) = cur.next_f32() else { break };
                let Some(y) = cur.next_f32() else { break };
                let prev = pt;
                let (c1, c2, end) = if rel {
                    (
                        Point::new(pt.x + x1, pt.y + y1),
                        Point::new(pt.x + x2, pt.y + y2),
                        Point::new(pt.x + x, pt.y + y),
                    )
                } else {
                    (Point::new(x1, y1), Point::new(x2, y2), Point::new(x, y))
                };
                pb.cubic_to(c1, c2, end);
                let out_a = if (c1.x - prev.x).hypot(c1.y - prev.y) > 1e-4 {
                    (c1.y - prev.y).atan2(c1.x - prev.x)
                } else {
                    (end.y - prev.y).atan2(end.x - prev.x)
                };
                let in_a = if (end.x - c2.x).hypot(end.y - c2.y) > 1e-4 {
                    (end.y - c2.y).atan2(end.x - c2.x)
                } else {
                    (end.y - prev.y).atan2(end.x - prev.x)
                };
                push_seg_vertex(&mut verts, prev, end, out_a, in_a);
                last_ctrl = c2;
                pt = end;
                prev_cmd = cmd;
            }
            b'S' | b's' => {
                let rel = cmd == b's';
                let Some(x2) = cur.next_f32() else { break };
                let Some(y2) = cur.next_f32() else { break };
                let Some(x) = cur.next_f32() else { break };
                let Some(y) = cur.next_f32() else { break };
                let prev = pt;
                let c1 = if matches!(prev_cmd, b'C' | b'c' | b'S' | b's') {
                    Point::new(2.0 * pt.x - last_ctrl.x, 2.0 * pt.y - last_ctrl.y)
                } else {
                    pt
                };
                let (c2, end) = if rel {
                    (
                        Point::new(pt.x + x2, pt.y + y2),
                        Point::new(pt.x + x, pt.y + y),
                    )
                } else {
                    (Point::new(x2, y2), Point::new(x, y))
                };
                pb.cubic_to(c1, c2, end);
                let out_a = (c1.y - prev.y).atan2(c1.x - prev.x);
                let in_a = (end.y - c2.y).atan2(end.x - c2.x);
                push_seg_vertex(&mut verts, prev, end, out_a, in_a);
                last_ctrl = c2;
                pt = end;
                prev_cmd = cmd;
            }
            b'Q' | b'q' => {
                let rel = cmd == b'q';
                let Some(x1) = cur.next_f32() else { break };
                let Some(y1) = cur.next_f32() else { break };
                let Some(x) = cur.next_f32() else { break };
                let Some(y) = cur.next_f32() else { break };
                let prev = pt;
                let (c1, end) = if rel {
                    (
                        Point::new(pt.x + x1, pt.y + y1),
                        Point::new(pt.x + x, pt.y + y),
                    )
                } else {
                    (Point::new(x1, y1), Point::new(x, y))
                };
                pb.quad_to(c1, end);
                let out_a = (c1.y - prev.y).atan2(c1.x - prev.x);
                let in_a = (end.y - c1.y).atan2(end.x - c1.x);
                push_seg_vertex(&mut verts, prev, end, out_a, in_a);
                last_ctrl = c1;
                pt = end;
                prev_cmd = cmd;
            }
            b'T' | b't' => {
                let rel = cmd == b't';
                let Some(x) = cur.next_f32() else { break };
                let Some(y) = cur.next_f32() else { break };
                let prev = pt;
                let c1 = if matches!(prev_cmd, b'Q' | b'q' | b'T' | b't') {
                    Point::new(2.0 * pt.x - last_ctrl.x, 2.0 * pt.y - last_ctrl.y)
                } else {
                    pt
                };
                let end = if rel {
                    Point::new(pt.x + x, pt.y + y)
                } else {
                    Point::new(x, y)
                };
                pb.quad_to(c1, end);
                let out_a = (c1.y - prev.y).atan2(c1.x - prev.x);
                let in_a = (end.y - c1.y).atan2(end.x - c1.x);
                push_seg_vertex(&mut verts, prev, end, out_a, in_a);
                last_ctrl = c1;
                pt = end;
                prev_cmd = cmd;
            }
            b'A' | b'a' => {
                let rel = cmd == b'a';
                let Some(rx) = cur.next_f32() else { break };
                let Some(ry) = cur.next_f32() else { break };
                let Some(x_rot) = cur.next_f32() else { break };
                let Some(large_arc) = cur.next_flag() else { break };
                let Some(sweep) = cur.next_flag() else { break };
                let Some(x) = cur.next_f32() else { break };
                let Some(y) = cur.next_f32() else { break };
                let prev = pt;
                let end = if rel {
                    Point::new(pt.x + x, pt.y + y)
                } else {
                    Point::new(x, y)
                };
                append_svg_arc(&mut pb, pt, end, rx, ry, x_rot, large_arc, sweep);
                let ang = (end.y - prev.y).atan2(end.x - prev.x);
                push_seg_vertex(&mut verts, prev, end, ang, ang);
                pt = end;
                prev_cmd = cmd;
            }
            b'Z' | b'z' => {
                pb.close();
                if (subpath_start.x - pt.x).hypot(subpath_start.y - pt.y) > 1e-4 {
                    let ang = (subpath_start.y - pt.y).atan2(subpath_start.x - pt.x);
                    push_seg_vertex(&mut verts, pt, subpath_start, ang, ang);
                }
                pt = subpath_start;
                prev_cmd = cmd;
                cmd = 0;
            }
            _ => {
                break;
            }
        }
    }

    pb.detach()
}

/// Converts an SVG elliptical arc (W3C SVG 1.1 Appendix F.6 endpoint parameterization)
/// into exact cubic Bézier segments on `pb`.
#[allow(clippy::too_many_arguments)]
fn append_svg_arc(
    pb: &mut PathBuilder,
    start: Point,
    end: Point,
    rx_in: f32,
    ry_in: f32,
    x_axis_rot_deg: f32,
    large_arc: bool,
    sweep: bool,
) {
    if (start.x - end.x).abs() < 1e-6 && (start.y - end.y).abs() < 1e-6 {
        return;
    }
    let mut rx = rx_in.abs();
    let mut ry = ry_in.abs();
    if rx < 1e-6 || ry < 1e-6 {
        pb.line_to(end);
        return;
    }

    let phi = x_axis_rot_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();

    let dx2 = (start.x - end.x) * 0.5;
    let dy2 = (start.y - end.y) * 0.5;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;

    // Ensure radii are large enough (F.6.6).
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }

    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = (rx2 * y1p2 + ry2 * x1p2).max(1e-12);
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let coef = sign * (num / den).sqrt();

    let cxp = coef * (rx * y1p / ry);
    let cyp = coef * (-ry * x1p / rx);

    let cx = cos_phi * cxp - sin_phi * cyp + (start.x + end.x) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (start.y + end.y) * 0.5;

    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;

    let vec_angle = |ax: f32, ay: f32, bx: f32, by: f32| -> f32 {
        let dot = ax * bx + ay * by;
        let det = ax * by - ay * bx;
        det.atan2(dot)
    };

    let theta1 = vec_angle(1.0, 0.0, ux, uy);
    let mut dtheta = vec_angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= std::f32::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += std::f32::consts::TAU;
    }

    let segs = (dtheta.abs() / std::f32::consts::FRAC_PI_2)
        .ceil()
        .max(1.0) as usize;
    let delta = dtheta / segs as f32;
    let alpha = (4.0 / 3.0) * (delta * 0.25).tan();

    let map_pt = |px: f32, py: f32| -> Point {
        Point::new(
            cx + cos_phi * (rx * px) - sin_phi * (ry * py),
            cy + sin_phi * (rx * px) + cos_phi * (ry * py),
        )
    };

    for k in 0..segs {
        let t1 = theta1 + (k as f32) * delta;
        let t2 = t1 + delta;
        let (s1, c1) = t1.sin_cos();
        let (s2, c2) = t2.sin_cos();

        let cp1 = map_pt(c1 - alpha * s1, s1 + alpha * c1);
        let cp2 = map_pt(c2 + alpha * s2, s2 - alpha * c2);
        let seg_end = if k + 1 == segs {
            end
        } else {
            map_pt(c2, s2)
        };
        pb.cubic_to(cp1, cp2, seg_end);
    }
}

// ---------------------------------------------------------------------------
// Transform parser
// ---------------------------------------------------------------------------

/// Parses an SVG `transform` attribute string into a Skia `Matrix`.
pub fn parse_svg_transform(input: &str) -> Matrix {
    let mut matrix = Matrix::new_identity();
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b',') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        let name = &input[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if name.is_empty() || i >= bytes.len() || bytes[i] != b'(' {
            break;
        }
        i += 1; // skip '('
        let args_start = i;
        while i < bytes.len() && bytes[i] != b')' {
            i += 1;
        }
        let args_str = &input[args_start..i];
        if i < bytes.len() && bytes[i] == b')' {
            i += 1;
        }

        let nums = parse_number_list(args_str);
        let step = match name {
            "translate" => {
                if let Some(&tx) = nums.first() {
                    let ty = nums.get(1).copied().unwrap_or(0.0);
                    Some(Matrix::translate((tx, ty)))
                } else {
                    None
                }
            }
            "scale" => {
                if let Some(&sx) = nums.first() {
                    let sy = nums.get(1).copied().unwrap_or(sx);
                    Some(Matrix::scale((sx, sy)))
                } else {
                    None
                }
            }
            "rotate" => {
                if let Some(&deg) = nums.first() {
                    if nums.len() >= 3 {
                        let cx = nums[1];
                        let cy = nums[2];
                        let mut m = Matrix::translate((cx, cy));
                        m = m * Matrix::rotate_deg(deg);
                        m = m * Matrix::translate((-cx, -cy));
                        Some(m)
                    } else {
                        Some(Matrix::rotate_deg(deg))
                    }
                } else {
                    None
                }
            }
            "skewX" => nums.first().map(|&deg| {
                let mut m = Matrix::new_identity();
                m.set_skew_x(deg.to_radians().tan());
                m
            }),
            "skewY" => nums.first().map(|&deg| {
                let mut m = Matrix::new_identity();
                m.set_skew_y(deg.to_radians().tan());
                m
            }),
            "matrix" if nums.len() >= 6 => Some(Matrix::new_all(
                nums[0], nums[2], nums[4], nums[1], nums[3], nums[5], 0.0, 0.0, 1.0,
            )),
            _ => None,
        };

        if let Some(m) = step {
            matrix = matrix * m;
        }
    }

    matrix
}

// ---------------------------------------------------------------------------
// Paint & Gradient Shaders
// ---------------------------------------------------------------------------

fn paint_path(canvas: &Canvas, path: &Path, style: &SvgStyle, ctx: &RenderCtx<'_>) {
    let bounds = path.bounds();

    if let Some(fill_paint) = build_fill_paint(style, bounds, ctx) {
        canvas.draw_path(path, &fill_paint);
    }

    if let Some(stroke_paint) = build_stroke_paint(style, bounds, ctx) {
        canvas.draw_path(path, &stroke_paint);
    }
}

fn apply_opacity_to_color(c: Color, opacity: f32) -> Color {
    let a = ((c.a() as f32) * opacity.clamp(0.0, 1.0)).round() as u8;
    Color::from_argb(a, c.r(), c.g(), c.b())
}

fn configure_paint_source(
    paint: &mut Paint,
    source: &SvgPaint,
    opacity: f32,
    current_color: Color,
    bounds: &Rect,
    ctx: &RenderCtx<'_>,
) -> bool {
    if opacity <= 0.001 {
        return false;
    }
    match source {
        SvgPaint::None => false,
        SvgPaint::CurrentColor => {
            let c = apply_opacity_to_color(current_color, opacity);
            if c.a() == 0 {
                return false;
            }
            paint.set_color(c);
            true
        }
        SvgPaint::Color(c) => {
            let eff = apply_opacity_to_color(*c, opacity);
            if eff.a() == 0 {
                return false;
            }
            paint.set_color(eff);
            true
        }
        SvgPaint::Url(id, fallback) => {
            if let Some(grad) = ctx.svg.defs.get(id) {
                match build_gradient_shader(grad, opacity, bounds, ctx) {
                    GradientResult::Shader(shader) => {
                        paint.set_shader(shader);
                        return true;
                    }
                    GradientResult::Solid(c) => {
                        if c.a() > 0 {
                            paint.set_color(c);
                            return true;
                        }
                        return false;
                    }
                    GradientResult::None => {}
                }
            }
            if let Some(fb) = fallback {
                let eff = apply_opacity_to_color(*fb, opacity);
                if eff.a() > 0 {
                    paint.set_color(eff);
                    return true;
                }
            }
            false
        }
    }
}

fn build_fill_paint(style: &SvgStyle, bounds: &Rect, ctx: &RenderCtx<'_>) -> Option<Paint> {
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_style(PaintStyle::Fill);
    if configure_paint_source(
        &mut paint,
        &style.fill,
        style.fill_opacity,
        style.color,
        bounds,
        ctx,
    ) {
        Some(paint)
    } else {
        None
    }
}

fn build_stroke_paint(style: &SvgStyle, bounds: &Rect, ctx: &RenderCtx<'_>) -> Option<Paint> {
    if style.stroke_width <= 0.0 {
        return None;
    }
    let mut paint = Paint::default();
    paint.set_anti_alias(true);
    paint.set_style(PaintStyle::Stroke);
    paint.set_stroke_width(style.stroke_width);
    paint.set_stroke_cap(style.stroke_linecap);
    paint.set_stroke_join(style.stroke_linejoin);
    paint.set_stroke_miter(style.stroke_miterlimit);

    if let Some(ref dashes) = style.stroke_dasharray {
        if !dashes.is_empty() {
            let intervals: Vec<f32> = if dashes.len() % 2 == 1 {
                dashes.iter().chain(dashes.iter()).copied().collect()
            } else {
                dashes.clone()
            };
            let sum: f32 = intervals.iter().sum();
            if sum > 0.0 {
                if let Some(pe) = PathEffect::dash(&intervals, style.stroke_dashoffset) {
                    paint.set_path_effect(pe);
                }
            }
        }
    }

    if configure_paint_source(
        &mut paint,
        &style.stroke,
        style.stroke_opacity,
        style.color,
        bounds,
        ctx,
    ) {
        Some(paint)
    } else {
        None
    }
}

enum GradientResult {
    Shader(Shader),
    Solid(Color),
    None,
}

fn build_gradient_shader(
    grad: &SvgGradient,
    paint_opacity: f32,
    bounds: &Rect,
    ctx: &RenderCtx<'_>,
) -> GradientResult {
    let stops = match grad {
        SvgGradient::Linear { stops, .. } | SvgGradient::Radial { stops, .. } => stops,
    };
    if stops.is_empty() {
        return GradientResult::None;
    }
    if stops.len() == 1 {
        let s = stops[0];
        return GradientResult::Solid(apply_opacity_to_color(s.color, s.opacity * paint_opacity));
    }

    let mut colors: Vec<Color> = Vec::with_capacity(stops.len());
    let mut positions: Vec<f32> = Vec::with_capacity(stops.len());
    let mut max_pos = 0.0f32;
    for s in stops {
        colors.push(apply_opacity_to_color(s.color, s.opacity * paint_opacity));
        // SVG requires stop offsets to be monotonically non-decreasing.
        let pos = s.offset.clamp(max_pos, 1.0);
        max_pos = pos;
        positions.push(pos);
    }

    match grad {
        SvgGradient::Linear {
            x1,
            y1,
            x2,
            y2,
            units,
            spread,
            transform,
            ..
        } => {
            let grad_mx = transform.as_deref().map(parse_svg_transform);
            let (p0, p1, local_mx) = match units {
                GradientUnits::ObjectBoundingBox => {
                    let bw = bounds.width();
                    let bh = bounds.height();
                    if bw <= 0.0 && bh <= 0.0 {
                        return GradientResult::Solid(*colors.last().unwrap());
                    }
                    if let Some(gm) = grad_mx {
                        let bbox_mx = Matrix::translate((bounds.left, bounds.top))
                            * Matrix::scale((bw.max(1e-4), bh.max(1e-4)));
                        (
                            Point::new(x1.resolve_bbox(), y1.resolve_bbox()),
                            Point::new(x2.resolve_bbox(), y2.resolve_bbox()),
                            Some(bbox_mx * gm),
                        )
                    } else {
                        (
                            Point::new(
                                bounds.left + x1.resolve_bbox() * bw,
                                bounds.top + y1.resolve_bbox() * bh,
                            ),
                            Point::new(
                                bounds.left + x2.resolve_bbox() * bw,
                                bounds.top + y2.resolve_bbox() * bh,
                            ),
                            None,
                        )
                    }
                }
                GradientUnits::UserSpaceOnUse => (
                    Point::new(
                        x1.resolve_user_space(ctx.viewport_w),
                        y1.resolve_user_space(ctx.viewport_h),
                    ),
                    Point::new(
                        x2.resolve_user_space(ctx.viewport_w),
                        y2.resolve_user_space(ctx.viewport_h),
                    ),
                    grad_mx,
                ),
            };

            if (p0.x - p1.x).abs() < 1e-6 && (p0.y - p1.y).abs() < 1e-6 {
                return GradientResult::Solid(*colors.last().unwrap());
            }

            match Shader::linear_gradient(
                (p0, p1),
                colors.as_slice(),
                Some(positions.as_slice()),
                *spread,
                None,
                local_mx.as_ref(),
            ) {
                Some(sh) => GradientResult::Shader(sh),
                None => GradientResult::Solid(*colors.last().unwrap()),
            }
        }
        SvgGradient::Radial {
            cx,
            cy,
            r,
            fx,
            fy,
            units,
            spread,
            transform,
            ..
        } => {
            let grad_mx = transform.as_deref().map(parse_svg_transform);
            let (center, radius, focal, local_mx) = match units {
                GradientUnits::ObjectBoundingBox => {
                    let bw = bounds.width();
                    let bh = bounds.height();
                    if bw <= 0.0 || bh <= 0.0 {
                        return GradientResult::Solid(*colors.last().unwrap());
                    }
                    let c = Point::new(cx.resolve_bbox(), cy.resolve_bbox());
                    let rad = r.resolve_bbox();
                    let f = Point::new(
                        fx.map_or(c.x, SvgCoord::resolve_bbox),
                        fy.map_or(c.y, SvgCoord::resolve_bbox),
                    );
                    let bbox_mx = Matrix::translate((bounds.left, bounds.top))
                        * Matrix::scale((bw, bh));
                    let mx = match grad_mx {
                        Some(gm) => bbox_mx * gm,
                        None => bbox_mx,
                    };
                    (c, rad, f, Some(mx))
                }
                GradientUnits::UserSpaceOnUse => {
                    let c = Point::new(
                        cx.resolve_user_space(ctx.viewport_w),
                        cy.resolve_user_space(ctx.viewport_h),
                    );
                    let rad = r.resolve_user_space(ctx.viewport_diag);
                    let f = Point::new(
                        fx.map_or(c.x, |v| v.resolve_user_space(ctx.viewport_w)),
                        fy.map_or(c.y, |v| v.resolve_user_space(ctx.viewport_h)),
                    );
                    (c, rad, f, grad_mx)
                }
            };

            if radius <= 1e-6 {
                return GradientResult::Solid(*colors.last().unwrap());
            }

            let focal_differs =
                (focal.x - center.x).abs() > 1e-5 || (focal.y - center.y).abs() > 1e-5;
            let shader = if focal_differs {
                Shader::two_point_conical_gradient(
                    focal,
                    0.0,
                    center,
                    radius,
                    colors.as_slice(),
                    Some(positions.as_slice()),
                    *spread,
                    None,
                    local_mx.as_ref(),
                )
            } else {
                Shader::radial_gradient(
                    center,
                    radius,
                    colors.as_slice(),
                    Some(positions.as_slice()),
                    *spread,
                    None,
                    local_mx.as_ref(),
                )
            };

            match shader {
                Some(sh) => GradientResult::Shader(sh),
                None => GradientResult::Solid(*colors.last().unwrap()),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Vector <text> & <tspan> rendering
// ---------------------------------------------------------------------------

struct TextSegment {
    text: String,
    style: SvgStyle,
    opacity: f32,
    abs_x: Option<f32>,
    abs_y: Option<f32>,
    dx: f32,
    dy: f32,
}

/// Single-font part of a text segment, in visual order.
struct SvgTextPiece {
    text: String,
    cached: Rc<CachedFont>,
    shaped: Option<ShapedRun>,
    width: f32,
}

/// Resolves fonts for a text segment and shapes it. Returns the segment's leading font (used
/// for its vertical metrics) and its pieces.
#[inline(never)]
fn layout_svg_text(
    text: &str,
    style: &SvgStyle,
    fonts: &FontRegistry,
) -> (Rc<CachedFont>, Vec<SvgTextPiece>) {
    let piece = |text: &str, cached: Rc<CachedFont>, direction, unicode_bidi| {
        let shaped = if needs_complex_shaping(text, direction, unicode_bidi) {
            cached.shape_font().and_then(|font| {
                shape_run_with_options(
                    font,
                    cached.size_px,
                    text,
                    direction,
                    unicode_bidi,
                    0.0,
                    0.0,
                    ShapeOptions {
                        features: &[],
                        replace_missing: fonts.replace_missing(),
                    },
                )
            })
        } else {
            None
        };
        let width = shaped
            .as_ref()
            .map(|sh| sh.advance_width)
            .unwrap_or_else(|| cached.measure_str_fast(text, 0.0, 0.0));
        SvgTextPiece {
            text: text.to_string(),
            cached,
            shaped,
            width,
        }
    };

    let runs = match fonts.itemize_text(
        text,
        &style.font_family,
        style.font_size,
        style.font_weight,
        style.font_italic,
    ) {
        TextFontRuns::Single(slot) => vec![(0, text.len(), slot)],
        TextFontRuns::Multiple(runs) => runs,
    };
    let lead = fonts.resolve_cached_slot(runs[0].2, style.font_size);
    let lead_covers_all = runs.len() == 1
        || text
            .chars()
            .all(|ch| lead.has_glyph(ch) || absent_kind(ch) != AbsentKind::Visible);
    if lead_covers_all {
        let whole = piece(text, Rc::clone(&lead), style.direction, style.unicode_bidi);
        return (lead, vec![whole]);
    }

    // Several fonts: split at font and BiDi level changes, then order the parts visually.
    let levels = compute_line_bidi_levels(text, style.direction, style.unicode_bidi);
    let mut parts: Vec<((usize, usize, ResolvedFontSlot), u8)> = Vec::new();
    for (start, end, slot) in runs {
        let mut from = start;
        for (rel, _) in text[start..end].char_indices().skip(1) {
            let at = start + rel;
            if levels[at] != levels[from] {
                parts.push(((from, at, slot), levels[from]));
                from = at;
            }
        }
        parts.push(((from, end, slot), levels[from]));
    }
    reorder_bidi_levels(&mut parts);
    let pieces = parts
        .into_iter()
        .map(|((start, end, slot), level)| {
            let sub = &text[start..end];
            let cached = fonts.resolve_cached_slot(slot, style.font_size);
            if level & 1 == 1 {
                piece(sub, cached, Direction::Rtl, UnicodeBidi::BidiOverride)
            } else {
                piece(sub, cached, Direction::Ltr, UnicodeBidi::Normal)
            }
        })
        .collect();
    (lead, pieces)
}

#[inline(never)]
fn draw_svg_text(
    canvas: &Canvas,
    pieces: &[SvgTextPiece],
    style: &SvgStyle,
    x: f32,
    y: f32,
    paint: &Paint,
    fonts: &FontRegistry,
) {
    let mut x = x;
    for piece in pieces {
        let origin = Point::new(x, y);
        x += piece.width;
        let Some(shaped) = piece.shaped.as_ref().filter(|sh| !sh.glyphs.is_empty()) else {
            let text = &piece.text;
            draw_unshaped(
                canvas,
                fonts,
                &style.font_family,
                &piece.cached,
                text,
                origin,
                (0.0, 0.0),
                paint,
            );
            continue;
        };
        fonts.record_missing(&style.font_family, &shaped.missing);
        let mut builder = TextBlobBuilder::new();
        let text_bytes = piece.text.as_bytes();
        let max_c = text_bytes.len().saturating_sub(1) as u32;
        let (glyphs, positions, utf8_buf, clusters) = builder.alloc_run_text_pos(
            &piece.cached.font,
            shaped.glyphs.len(),
            text_bytes.len(),
            None,
        );
        utf8_buf.copy_from_slice(text_bytes);
        for (i, g) in shaped.glyphs.iter().enumerate() {
            glyphs[i] = g.glyph_id;
            positions[i] = Point::new(g.x_pos, g.y_pos);
            clusters[i] = g.cluster.min(max_c);
        }
        if let Some(blob) = builder.make() {
            canvas.draw_text_blob(&blob, origin, paint);
        }
    }
}

#[inline(never)]
fn render_text_node<'a>(
    canvas: &Canvas,
    node: &'a SvgNode,
    style: &SvgStyle,
    ctx: &RenderCtx<'a>,
    ancestors: &mut Vec<&'a SvgNode>,
) {
    let base_x = node
        .attr("x")
        .and_then(|v| first_length(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let base_y = node
        .attr("y")
        .and_then(|v| first_length(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);
    let base_dx = node
        .attr("dx")
        .and_then(|v| first_length(v, ctx.viewport_w, style.font_size))
        .unwrap_or(0.0);
    let base_dy = node
        .attr("dy")
        .and_then(|v| first_length(v, ctx.viewport_h, style.font_size))
        .unwrap_or(0.0);

    let mut segments: Vec<TextSegment> = Vec::new();
    ancestors.push(node);
    collect_text_segments(node, style, ctx, ancestors, &mut segments, true);
    ancestors.pop();
    if segments.is_empty() {
        return;
    }

    // Trim leading whitespace on first segment and trailing whitespace on last segment
    // (SVG default whitespace handling).
    if let Some(first) = segments.first_mut() {
        let trimmed = first.text.trim_start_matches(is_css_space);
        if trimmed.len() != first.text.len() {
            first.text = trimmed.to_string();
        }
    }
    if let Some(last) = segments.last_mut() {
        let trimmed = last.text.trim_end_matches(is_css_space);
        if trimmed.len() != last.text.len() {
            last.text = trimmed.to_string();
        }
    }

    // Group contiguous segments into anchored chunks (a new chunk starts whenever `abs_x` is set).
    let mut cursor_x = base_x + base_dx;
    let mut cursor_y = base_y + base_dy;
    let mut idx = 0;

    while idx < segments.len() {
        if let Some(ax) = segments[idx].abs_x {
            cursor_x = ax;
        }
        if let Some(ay) = segments[idx].abs_y {
            cursor_y = ay;
        }

        // Find end of chunk sharing the same horizontal anchor.
        let chunk_start = idx;
        let mut chunk_end = idx + 1;
        while chunk_end < segments.len() && segments[chunk_end].abs_x.is_none() {
            chunk_end += 1;
        }

        // Measure total chunk width for `text-anchor` alignment, shaping complex/RTL runs via rustybuzz.
        let mut chunk_w = 0.0f32;
        let mut seg_metrics = Vec::with_capacity(chunk_end - chunk_start);
        for seg in &segments[chunk_start..chunk_end] {
            let (cached, pieces) = layout_svg_text(&seg.text, &seg.style, ctx.fonts);
            let w: f32 = pieces.iter().map(|p| p.width).sum();
            chunk_w += seg.dx + w;
            seg_metrics.push((w, cached, pieces));
        }

        let anchor = segments[chunk_start].style.text_anchor;
        let anchor_offset = match anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => -chunk_w * 0.5,
            TextAnchor::End => -chunk_w,
        };

        let mut draw_x = cursor_x + anchor_offset;
        for (offset_i, seg) in segments[chunk_start..chunk_end].iter().enumerate() {
            if let Some(ay) = seg.abs_y {
                cursor_y = ay;
            }
            draw_x += seg.dx;
            cursor_y += seg.dy;

            let (w, ref cached, ref pieces) = seg_metrics[offset_i];
            if !seg.text.is_empty() && seg.opacity > 0.001 && !seg.style.visibility_hidden {
                let baseline_shift = match seg.style.dominant_baseline {
                    DominantBaseline::Auto => 0.0,
                    DominantBaseline::Middle | DominantBaseline::Central => {
                        (cached.ascent - cached.descent) * 0.5
                    }
                    DominantBaseline::Hanging => cached.ascent * 0.85,
                };
                let draw_y = cursor_y + baseline_shift;
                let text_bounds = Rect::from_xywh(
                    draw_x,
                    draw_y - cached.ascent,
                    w.max(1.0),
                    (cached.ascent + cached.descent).max(1.0),
                );

                let need_layer = seg.opacity < 0.999;
                if need_layer {
                    canvas.save_layer_alpha_f(None, seg.opacity);
                }

                if let Some(fill_paint) = build_fill_paint(&seg.style, &text_bounds, ctx) {
                    draw_svg_text(canvas, pieces, &seg.style, draw_x, draw_y, &fill_paint, ctx.fonts);
                }
                if let Some(stroke_paint) = build_stroke_paint(&seg.style, &text_bounds, ctx) {
                    draw_svg_text(canvas, pieces, &seg.style, draw_x, draw_y, &stroke_paint, ctx.fonts);
                }

                if need_layer {
                    canvas.restore();
                }
            }
            draw_x += w;
        }

        cursor_x += chunk_w;
        idx = chunk_end;
    }
}

fn collect_text_segments<'a>(
    node: &'a SvgNode,
    style: &SvgStyle,
    ctx: &RenderCtx<'a>,
    ancestors: &mut Vec<&'a SvgNode>,
    out: &mut Vec<TextSegment>,
    is_root_text: bool,
) {
    let mut pending_abs_x = if is_root_text {
        None
    } else {
        node.attr("x")
            .and_then(|v| first_length(v, ctx.viewport_w, style.font_size))
    };
    let mut pending_abs_y = if is_root_text {
        None
    } else {
        node.attr("y")
            .and_then(|v| first_length(v, ctx.viewport_h, style.font_size))
    };
    let mut pending_dx = if is_root_text {
        0.0
    } else {
        node.attr("dx")
            .and_then(|v| first_length(v, ctx.viewport_w, style.font_size))
            .unwrap_or(0.0)
    };
    let mut pending_dy = if is_root_text {
        0.0
    } else {
        node.attr("dy")
            .and_then(|v| first_length(v, ctx.viewport_h, style.font_size))
            .unwrap_or(0.0)
    };

    for ch in &node.children {
        if ch.tag == "#text" {
            let collapsed = collapse_svg_whitespace(&ch.text);
            if collapsed.is_empty() {
                continue;
            }
            out.push(TextSegment {
                text: collapsed,
                style: style.clone(),
                opacity: 1.0,
                abs_x: pending_abs_x.take(),
                abs_y: pending_abs_y.take(),
                dx: std::mem::take(&mut pending_dx),
                dy: std::mem::take(&mut pending_dy),
            });
        } else if ch.tag == "tspan" || ch.tag == "a" {
            let (child_style, child_opacity, display_none, _) =
                style.apply_node(ch, ancestors, &ctx.svg.css_rules, ctx.viewport_diag);
            if display_none || child_opacity <= 0.001 {
                continue;
            }
            let before = out.len();
            ancestors.push(ch);
            collect_text_segments(ch, &child_style, ctx, ancestors, out, false);
            ancestors.pop();
            for seg in &mut out[before..] {
                seg.opacity *= child_opacity;
            }
            if let Some(first) = out.get_mut(before) {
                if first.abs_x.is_none() {
                    first.abs_x = pending_abs_x.take();
                }
                if first.abs_y.is_none() {
                    first.abs_y = pending_abs_y.take();
                }
                first.dx += std::mem::take(&mut pending_dx);
                first.dy += std::mem::take(&mut pending_dy);
            }
        }
    }
}

fn first_length(val: &str, basis: f32, font_size: f32) -> Option<f32> {
    let tok = val
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .find(|t| !t.is_empty())?;
    parse_length_with_basis(tok, basis, font_size)
}

fn collapse_svg_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_ws = false;
    for ch in s.chars() {
        if ch.is_ascii_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
            }
        } else {
            out.push(ch);
            prev_ws = false;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use skia_safe::pdf;

    fn render_svg_to_pdf(xml: &str, w: f32, h: f32, current_color: Color) -> Vec<u8> {
        let svg = parse_svg(xml).expect("valid SVG");
        let fonts = FontRegistry::new();
        let mut buf = Vec::new();
        let mut doc = pdf::new_document(&mut buf, None);
        let mut page = doc.begin_page((w * 0.75, h * 0.75), None);
        let canvas = page.canvas();
        canvas.scale((0.75, 0.75));
        render_svg(
            canvas,
            &svg,
            Rect::from_xywh(0.0, 0.0, w, h),
            current_color,
            &fonts,
        );
        doc = page.end_page();
        doc.close();
        buf
    }

    #[test]
    fn parses_svg_dimensions_viewbox_entities_and_comments() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <!-- Leading comment -->
        <svg xmlns="http://www.w3.org/2000/svg" width="240px" height="120px" viewBox="0 0 120 60" preserveAspectRatio="xMinYMid slice">
            <title>Sales &amp; Revenue</title>
            <g fill="currentColor">
                <rect x="4" y="4" width="20" height="20" rx="3" />
                <text x="10" y="30">Q1 &lt;2026&gt; &#x20AC;100</text>
            </g>
        </svg>"#;

        let parsed = parse_svg(xml).expect("should parse SVG");
        assert_eq!(parsed.width, Some(240.0));
        assert_eq!(parsed.height, Some(120.0));
        assert_eq!(parsed.view_box, Some((0.0, 0.0, 120.0, 60.0)));
        assert_eq!(parsed.preserve_aspect_ratio, "xMinYMid slice");
        assert_eq!(parsed.intrinsic_size(), (240.0, 120.0));

        // Percentage width/height falls back to viewBox intrinsic size.
        let pct_svg =
            parse_svg(r#"<svg width="100%" height="100%" viewBox="0 0 400 200"><rect width="400" height="200"/></svg>"#)
                .expect("should parse percent SVG");
        assert_eq!(pct_svg.width, None);
        assert_eq!(pct_svg.height, None);
        assert_eq!(pct_svg.intrinsic_size(), (400.0, 200.0));

        // Single explicit dimension preserves viewBox aspect ratio.
        let one_dim =
            parse_svg(r#"<svg width="200" viewBox="0 0 400 100"><circle cx="50" cy="50" r="40"/></svg>"#)
                .expect("should parse one-dim SVG");
        assert_eq!(one_dim.intrinsic_size(), (200.0, 50.0));

        // Fallback default 300x150 when no width/height/viewBox.
        let bare = parse_svg(r#"<svg><rect x="0" y="0" width="10" height="10"/></svg>"#)
            .expect("should parse bare SVG");
        assert_eq!(bare.intrinsic_size(), (300.0, 150.0));
    }

    #[test]
    fn parses_path_commands_including_compact_numbers_and_arc_flags() {
        // Test all commands: M, m, L, l, H, h, V, v, C, c, S, s, Q, q, T, t, A, a, Z, z
        let d = "M10-20L.5.5e-1H50h10V40v-5C60 50 70 50 80 40c5 5 10 5 15 0S105 30 110 40s10 10 15 0Q130 20 140 40q5 10 10 0T160 40t10 0A10 10 0 0 1 180 40a5 5 0 0110 0Z";
        let path = parse_path_data(d, PathFillType::EvenOdd);
        assert!(!path.is_empty());
        assert_eq!(path.fill_type(), PathFillType::EvenOdd);
        let bounds = path.bounds();
        assert!(bounds.left <= 0.51 && bounds.right >= 189.9);
        assert!(bounds.top <= -19.9 && bounds.bottom >= 40.0);

        // Implicit repeated L after M and implicit l after m
        let poly_path = parse_path_data("M0 0 10 0 10 10 0 10z", PathFillType::Winding);
        let b2 = poly_path.bounds();
        assert!((b2.width() - 10.0).abs() < 0.01);
        assert!((b2.height() - 10.0).abs() < 0.01);

        // Compact arc flags without spaces: `a5 5 0 0110 0`
        let arc_path = parse_path_data("M0 10a5 5 0 0110 0", PathFillType::Winding);
        assert!(!arc_path.is_empty());
        let b3 = arc_path.bounds();
        assert!((b3.right - 10.0).abs() < 0.1);
        assert!(b3.top <= 5.1);
    }

    #[test]
    fn renders_all_primitives_and_text_to_vector_pdf() {
        let xml = r##"<svg width="320" height="180" viewBox="0 0 320 180" xmlns="http://www.w3.org/2000/svg">
            <rect x="8" y="8" width="80" height="40" rx="6" fill="#2563eb" stroke="#1e3a8a" stroke-width="2" />
            <circle cx="140" cy="30" r="20" fill="currentColor" fill-opacity="0.8" />
            <ellipse cx="210" cy="30" rx="28" ry="16" fill="none" stroke="#10b981" stroke-width="3" stroke-dasharray="6,3" stroke-linecap="round" />
            <line x1="10" y1="75" x2="310" y2="75" stroke="#64748b" stroke-width="1.5" />
            <polyline points="10,120 40,95 70,115 100,85" fill="none" stroke="#f59e0b" stroke-width="2.5" stroke-linejoin="round" />
            <polygon points="150,90 180,130 120,130" fill="#ef4444" fill-rule="evenodd" />
            <text x="160" y="160" text-anchor="middle" dominant-baseline="middle" font-size="14" font-weight="bold" fill="#0f172a">
                Vector <tspan fill="#2563eb" font-style="italic">Chart</tspan>
            </text>
        </svg>"##;

        let pdf_bytes = render_svg_to_pdf(xml, 320.0, 180.0, Color::from_rgb(220, 38, 38));
        assert!(pdf_bytes.starts_with(b"%PDF-"));
        assert!(pdf_bytes.len() > 500);
    }

    #[test]
    fn renders_group_transforms_and_linear_radial_gradients() {
        let xml = r##"<svg width="240" height="140" viewBox="0 0 240 140" xmlns="http://www.w3.org/2000/svg">
            <defs>
                <linearGradient id="linGrad" x1="0%" y1="0%" x2="100%" y2="100%">
                    <stop offset="0%" stop-color="#3b82f6" />
                    <stop offset="100%" stop-color="#8b5cf6" stop-opacity="0.9" />
                </linearGradient>
                <radialGradient id="radGrad" cx="50%" cy="50%" r="50%" fx="35%" fy="35%">
                    <stop offset="0%" style="stop-color:#fef08a;stop-opacity:1" />
                    <stop offset="100%" style="stop-color:#ea580c;stop-opacity:1" />
                </radialGradient>
            </defs>
            <g transform="translate(10, 10) scale(1.1)" opacity="0.95">
                <rect x="0" y="0" width="90" height="60" rx="8" fill="url(#linGrad)" />
            </g>
            <g transform="rotate(15 170 60)">
                <circle cx="170" cy="60" r="35" fill="url(#radGrad)" />
            </g>
            <g transform="matrix(1 0 0.2 1 10 90)">
                <rect x="0" y="0" width="60" height="20" fill="#0f172a" />
            </g>
        </svg>"##;

        let parsed = parse_svg(xml).expect("should parse SVG with gradients");
        assert!(parsed.defs.contains_key("linGrad"));
        assert!(parsed.defs.contains_key("radGrad"));

        let pdf_bytes = render_svg_to_pdf(xml, 240.0, 140.0, Color::BLACK);
        assert!(pdf_bytes.starts_with(b"%PDF-"));
        assert!(pdf_bytes.len() > 500);

        // Verify transform matrix math directly.
        let m = parse_svg_transform("translate(10, 20) scale(2, 3)");
        let mapped = m.map_point(Point::new(5.0, 4.0));
        assert!((mapped.x - 20.0).abs() < 0.01);
        assert!((mapped.y - 32.0).abs() < 0.01);

        let rot = parse_svg_transform("rotate(90 10 10)");
        let rpt = rot.map_point(Point::new(20.0, 10.0));
        assert!((rpt.x - 10.0).abs() < 0.01);
        assert!((rpt.y - 20.0).abs() < 0.01);
    }

    #[test]
    fn decodes_svg_data_uris_url_encoded_and_base64() {
        let raw_svg = r##"<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="10" fill="#2563eb"/></svg>"##;
        let b64 = base64::engine::general_purpose::STANDARD.encode(raw_svg.as_bytes());
        let b64_uri = format!("data:image/svg+xml;base64,{b64}");
        let decoded_b64 = decode_svg_data_uri(&b64_uri).expect("decode base64 SVG");
        assert_eq!(decoded_b64, raw_svg);
        assert!(parse_svg(&decoded_b64).is_some());

        let pct_uri = "data:image/svg+xml;charset=utf-8,%3Csvg%20viewBox%3D%220%200%2024%2024%22%3E%3Cpath%20d%3D%22M2%202L22%2022%22%20stroke%3D%22%23ff0000%22/%3E%3C/svg%3E";
        let decoded_pct = decode_svg_data_uri(pct_uri).expect("decode percent-encoded SVG");
        assert!(decoded_pct.contains(r##"stroke="#ff0000""##));
        assert!(parse_svg(&decoded_pct).is_some());

        let plain_uri = "data:image/svg+xml,<svg width='16' height='16'><rect width='16' height='16' fill='green'/></svg>";
        let decoded_plain = decode_svg_data_uri(plain_uri).expect("decode plain SVG data URI");
        assert!(parse_svg(&decoded_plain).is_some());

        // Non-SVG data URIs must return None.
        assert!(decode_svg_data_uri("data:image/png;base64,iVBORw0KGgo=").is_none());
    }

    #[test]
    fn renders_full_html_document_with_inline_svg_data_uri_and_background_svg() {
        let icon_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 12l6 6L20 6" fill="none" stroke="#16a34a" stroke-width="3" stroke-linecap="round"/></svg>"##;
        let icon_b64 = base64::engine::general_purpose::STANDARD.encode(icon_svg.as_bytes());

        let html = format!(
            r##"<!doctype html>
            <html>
              <head>
                <style>
                  body {{ color: #1d4ed8; font-family: sans-serif; }}
                  .logo {{ width: 120px; color: #dc2626; }}
                  .bg-box {{
                    width: 160px;
                    height: 60px;
                    background-image: url("data:image/svg+xml;utf8,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20viewBox%3D%220%200%20160%2060%22%3E%3Crect%20width%3D%22160%22%20height%3D%2260%22%20fill%3D%22%23dbeafe%22%2F%3E%3C%2Fsvg%3E");
                  }}
                </style>
              </head>
              <body>
                <svg class="logo" viewBox="0 0 240 120">
                  <rect x="0" y="0" width="240" height="120" rx="12" fill="currentColor" />
                  <text x="120" y="65" text-anchor="middle" fill="#ffffff" font-size="20">LOGO</text>
                </svg>
                <img src="data:image/svg+xml;base64,{icon_b64}" width="32" height="32" alt="Check" />
                <img src="https://example.test/badge.svg" style="width: 40px;" alt="Remote SVG" />
                <div class="bg-box">Pattern box</div>
              </body>
            </html>"##
        );

        let mut req = crate::request::RenderRequest::default();
        req.html = html;
        req.print_background = true;
        req.images
            .insert("https://example.test/badge.svg".to_string(), icon_b64);

        let pdf_bytes = crate::render_pdf(&req).expect("full HTML+SVG render succeeds");
        assert!(pdf_bytes.starts_with(b"%PDF-"));
        assert!(pdf_bytes.len() > 1500);
    }

    #[test]
    fn renders_use_symbol_clippath_marker_embedded_style_and_cycle_guard() {
        let xml = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="120" viewBox="0 0 200 120">
            <style>
                .st0 { fill: #c2461f; stroke: #111111; stroke-width: 1.5; }
                #grp .box { fill: #2563eb; }
            </style>
            <defs>
                <symbol id="badge" viewBox="0 0 20 20">
                    <circle cx="10" cy="10" r="8" class="st0" />
                </symbol>
                <clipPath id="clip1">
                    <rect x="0" y="0" width="60" height="40" />
                </clipPath>
                <clipPath id="clipObb" clipPathUnits="objectBoundingBox">
                    <circle cx="0.5" cy="0.5" r="0.5" />
                </clipPath>
                <marker id="arrow" viewBox="0 0 10 10" refX="5" refY="5" markerWidth="6" markerHeight="6" orient="auto">
                    <path d="M 0 0 L 10 5 L 0 10 z" fill="#000000" />
                </marker>
                <g id="cycA"><use href="#cycB" /></g>
                <g id="cycB"><use href="#cycA" /></g>
            </defs>
            <marker id="stray-marker"><rect width="100" height="100" fill="red" /></marker>
            <pattern id="stray-pat"><rect width="50" height="50" fill="green" /></pattern>
            <g id="grp" clip-path="url(#clip1)">
                <rect class="box" x="0" y="0" width="100" height="60" />
            </g>
            <rect x="70" y="10" width="40" height="40" fill="#10b981" clip-path="url(#clipObb)" />
            <use href="#badge" x="120" y="10" width="30" height="30" />
            <line x1="10" y1="80" x2="180" y2="80" stroke="#111" stroke-width="2" marker-end="url(#arrow)" />
            <path d="M 10 105 L 90 95 L 170 105" fill="none" stroke="#333" stroke-width="2" marker-start="url(#arrow)" marker-mid="url(#arrow)" marker-end="url(#arrow)" />
            <use href="#cycA" />
        </svg>"##;

        let parsed = parse_svg(xml).expect("SVG should parse");
        assert!(parsed.get_by_id("badge").is_some());
        assert!(parsed.get_by_id("clip1").is_some());
        assert!(parsed.get_by_id("arrow").is_some());
        assert_eq!(parsed.css_rules.len(), 2);

        let pdf_bytes = render_svg_to_pdf(xml, 200.0, 120.0, Color::BLACK);
        assert!(pdf_bytes.starts_with(b"%PDF-"));
        assert!(pdf_bytes.len() > 800, "expected rendered SVG vector PDF");
    }
}

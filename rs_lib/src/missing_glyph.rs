//! Characters no font can draw: classification, per-render collection for the
//! `missing_glyph` warning, and text painting that never writes `.notdef` in PDF/A or PDF/UA output.

use std::cell::RefCell;
use std::rc::Rc;

use serde::Serialize;
use skia_safe::{Canvas, Paint, Point, TextBlobBuilder};

use crate::fonts::{CachedFont, FontRegistry, TextFontRuns};

/// Upper bound on the `(font-family, code point)` pairs kept per render (and per shaped run).
pub const MAX_REPORTED_MISSING: usize = 64;
const MAX_FAMILY_LABEL_CHARS: usize = 80;

/// Non-fatal diagnostic handed to the host next to the PDF bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RenderWarning {
    pub code: &'static str,
    pub message: String,
}

/// What a character without a glyph should look like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbsentKind {
    /// Format or control character: draws nothing and takes no space.
    Invisible,
    /// White space: draws nothing but keeps its advance.
    Space,
    /// Real content that is lost from the page.
    Visible,
}

/// Classifies `ch` for the case where the font has no glyph for it.
pub fn absent_kind(ch: char) -> AbsentKind {
    if ch == '\t' || (ch.is_whitespace() && !ch.is_control()) {
        return AbsentKind::Space;
    }
    let invisible = ch.is_control()
        || matches!(
            ch as u32,
            // Unicode `Default_Ignorable_Code_Point` plus interlinear annotation controls.
            0x00AD
                | 0x034F
                | 0x061C
                | 0x115F..=0x1160
                | 0x17B4..=0x17B5
                | 0x180B..=0x180F
                | 0x200B..=0x200F
                | 0x202A..=0x202E
                | 0x2060..=0x206F
                | 0x3164
                | 0xFE00..=0xFE0F
                | 0xFEFF
                | 0xFFA0
                | 0xFFF0..=0xFFFB
                | 0x1BCA0..=0x1BCA3
                | 0x1D173..=0x1D17A
                | 0xE0000..=0xE0FFF
        );
    if invisible {
        AbsentKind::Invisible
    } else {
        AbsentKind::Visible
    }
}

/// Bounded, ordered set of missing characters grouped by `font-family` list.
#[derive(Default)]
pub struct MissingGlyphs {
    groups: Vec<(Vec<String>, Vec<char>)>,
    count: usize,
    truncated: bool,
}

impl MissingGlyphs {
    fn record(&mut self, families: &[String], ch: char) {
        let group = self.groups.iter().position(|(f, _)| f == families);
        if group.is_some_and(|g| self.groups[g].1.contains(&ch)) {
            return;
        }
        if self.count >= MAX_REPORTED_MISSING {
            self.truncated = true;
            return;
        }
        self.count += 1;
        match group {
            Some(g) => self.groups[g].1.push(ch),
            None => self.groups.push((families.to_vec(), vec![ch])),
        }
    }

    fn to_warning(&self, replaced: bool) -> Option<RenderWarning> {
        if self.groups.is_empty() {
            return None;
        }
        let mut message = String::from("No font used for this text has a glyph for ");
        for (i, (families, chars)) in self.groups.iter().enumerate() {
            if i > 0 {
                message.push_str("; ");
            }
            for (j, ch) in chars.iter().enumerate() {
                if j > 0 {
                    message.push_str(", ");
                }
                message.push_str(&format!("U+{:04X}", *ch as u32));
            }
            let label: String = families
                .join(", ")
                .chars()
                .filter(|c| !c.is_control())
                .take(MAX_FAMILY_LABEL_CHARS)
                .collect();
            message.push_str(&format!(" (font-family: {label})"));
        }
        if self.truncated {
            message.push_str("; and more");
        }
        message.push_str(if replaced {
            ". Drawn as a replacement character because PDF/A and PDF/UA forbid .notdef; the original text is kept in /ActualText."
        } else {
            ". Left blank or drawn as an empty box in the PDF."
        });
        message.push_str(" Add a font that covers these characters.");
        Some(RenderWarning {
            code: "missing_glyph",
            message,
        })
    }
}

impl FontRegistry {
    /// Records characters that are lost from the page.
    pub fn record_missing(&self, families: &[String], chars: &[char]) {
        if chars.is_empty() {
            return;
        }
        let mut missing = self.missing.borrow_mut();
        for &ch in chars {
            missing.record(families, ch);
        }
    }

    /// The single `missing_glyph` warning for everything recorded so far, if anything was.
    pub fn missing_glyph_warning(&self) -> Option<RenderWarning> {
        self.missing.borrow().to_warning(self.replace_missing())
    }

    /// Resolves `text` across the font fallback chain for painters that draw plain,
    /// unshaped strings (list markers, form controls, `@page` margin boxes).
    #[inline(never)]
    pub fn plain_text(
        &self,
        text: &str,
        families: &[String],
        size_px: f32,
        weight: u16,
        italic: bool,
    ) -> PlainText {
        let runs: Vec<(Rc<CachedFont>, String)> =
            match self.itemize_text(text, families, size_px, weight, italic) {
                TextFontRuns::Single(slot) => {
                    vec![(self.resolve_cached_slot(slot, size_px), text.to_string())]
                }
                TextFontRuns::Multiple(subruns) => subruns
                    .into_iter()
                    .map(|(a, b, slot)| {
                        (self.resolve_cached_slot(slot, size_px), text[a..b].to_string())
                    })
                    .collect(),
            };
        let width = runs
            .iter()
            .map(|(cached, sub)| cached.measure_str_fast(sub, 0.0, 0.0))
            .sum();
        PlainText { runs, width }
    }
}

/// Plain string split into single-font runs.
pub struct PlainText {
    runs: Vec<(Rc<CachedFont>, String)>,
    pub width: f32,
}

impl PlainText {
    /// `true` when some visible character is in none of the fonts.
    pub fn has_missing(&self) -> bool {
        self.runs.iter().any(|(cached, sub)| {
            sub.chars()
                .any(|ch| !cached.has_glyph(ch) && absent_kind(ch) == AbsentKind::Visible)
        })
    }

    pub fn draw(
        &self,
        canvas: &Canvas,
        fonts: &FontRegistry,
        families: &[String],
        origin: Point,
        paint: &Paint,
    ) {
        let mut x = origin.x;
        for (cached, sub) in &self.runs {
            draw_unshaped(
                canvas,
                fonts,
                families,
                cached,
                sub,
                Point::new(x, origin.y),
                (0.0, 0.0),
                paint,
            );
            x += cached.measure_str_fast(sub, 0.0, 0.0);
        }
    }
}

/// Draws an unshaped single-font run at the baseline `origin` and records its missing
/// characters. `spacing` is `(letter-spacing, word-spacing)`.
///
/// Runs that need spacing or a replacement glyph are positioned glyph by glyph with their
/// UTF-8 text attached, so Skia writes `/ActualText` wherever the glyph's own Unicode value
/// differs from the source text.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub fn draw_unshaped(
    canvas: &Canvas,
    fonts: &FontRegistry,
    families: &[String],
    cached: &CachedFont,
    text: &str,
    origin: Point,
    spacing: (f32, f32),
    paint: &Paint,
) {
    let mut any_absent = false;
    if !(cached.all_ascii_covered && text.is_ascii() && !text.bytes().any(|b| b < 32 || b == 127)) {
        for ch in text.chars() {
            if !cached.has_glyph(ch) {
                any_absent = true;
                if absent_kind(ch) == AbsentKind::Visible {
                    fonts.record_missing(families, &[ch]);
                }
            }
        }
    }

    let (letter_spacing, word_spacing) = spacing;
    let replace = any_absent && fonts.replace_missing();
    if letter_spacing.abs() <= 0.001 && word_spacing.abs() <= 0.001 && !replace {
        canvas.draw_str(text, origin, &cached.font, paint);
        return;
    }

    // Glyph 0 can only remain here for a character that draws nothing in a font without a
    // space glyph, so leaving it out loses no ink.
    let keep = |gid: u16| gid != 0 || !replace;
    let glyph_count = text
        .chars()
        .filter(|&ch| keep(cached.char_glyph_and_width(ch).0))
        .count();
    if glyph_count == 0 {
        return;
    }
    let mut builder = TextBlobBuilder::new();
    let (glyphs, xs, utf8_buf, clusters) =
        builder.alloc_run_text_pos_h(&cached.font, glyph_count, origin.y, text.len(), None);
    utf8_buf.copy_from_slice(text.as_bytes());
    let mut cx = origin.x;
    let mut i = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        let (gid, adv) = cached.char_glyph_and_width(ch);
        if keep(gid) {
            glyphs[i] = gid;
            xs[i] = cx;
            clusters[i] = byte_idx as u32;
            i += 1;
        }
        cx += adv + letter_spacing;
        if ch == ' ' {
            cx += word_spacing;
        }
    }
    if let Some(blob) = builder.make() {
        canvas.draw_text_blob(&blob, Point::new(0.0, 0.0), paint);
    }
}

/// Per-render state embedded in [`FontRegistry`].
pub type MissingCell = RefCell<MissingGlyphs>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{render_document_with_warnings, RenderOutput};
    use crate::request::{CustomFontPayload, PdfALevel, PdfMetadataInput, RenderRequest};
    use base64::Engine;

    const REPRO: &str =
        "<p style=\"font-family:serif\">Check \u{2713} star \u{2605} CJK \u{4e2d}</p>";

    fn request(html: &str, pdfa: bool) -> RenderRequest {
        RenderRequest {
            html: html.to_string(),
            metadata: pdfa.then(|| PdfMetadataInput {
                pdfa: Some(PdfALevel::PdfA2b),
                ..PdfMetadataInput::default()
            }),
            ..RenderRequest::default()
        }
    }

    fn render(html: &str, pdfa: bool) -> RenderOutput {
        render_document_with_warnings(&request(html, pdfa)).expect("render")
    }

    fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
        hay.windows(needle.len()).position(|w| w == needle)
    }

    /// Inflated content streams that draw text.
    fn text_streams(pdf: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = pdf;
        while let Some(start) = find(rest, b"stream\n") {
            rest = &rest[start + 7..];
            let end = find(rest, b"endstream").unwrap_or(rest.len());
            let raw = &rest[..end];
            let data = miniz_oxide::inflate::decompress_to_vec_zlib(raw)
                .unwrap_or_else(|_| raw.to_vec());
            if find(&data, b" Tf").is_some() && find(&data, b"BT").is_some() {
                out.push(String::from_utf8_lossy(&data).into_owned());
            }
            rest = &rest[(end + 9).min(rest.len())..];
        }
        assert!(!out.is_empty(), "no text content stream found");
        out
    }

    /// Glyph ids shown on the page. `/ActualText` is a hex string too, but starts with a BOM.
    fn shown_glyphs(pdf: &[u8]) -> Vec<u16> {
        let mut gids = Vec::new();
        for stream in text_streams(pdf) {
            for part in stream.split('<').skip(1) {
                let hex = part.split('>').next().unwrap_or("");
                if hex.is_empty()
                    || hex.starts_with("FEFF")
                    || !hex.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    continue;
                }
                for gid in hex.as_bytes().chunks(4) {
                    let gid = std::str::from_utf8(gid).unwrap();
                    gids.push(u16::from_str_radix(gid, 16).unwrap());
                }
            }
        }
        assert!(!gids.is_empty(), "no glyphs shown");
        gids
    }

    fn assert_no_notdef(html: &str) -> RenderOutput {
        let out = render(html, true);
        assert!(!shown_glyphs(&out.pdf).contains(&0), "glyph 0 drawn for {html}");
        out
    }

    /// Open Sans with a character map that only has U+E000, like an icon font: no space,
    /// no `?`, no U+FFFD.
    fn icon_font() -> Vec<u8> {
        let mut font = crate::fonts::embedded_sans_regular_bytes().as_ref().clone();
        let cmap_at = font.len() as u32;
        let words: [u16; 18] = [
            0, 1, 3, 1, 0, 12, // header + one (3, 1) record, subtable at offset 12
            4, 32, 0, 4, 4, 1, 0, // format 4, length 32, 2 segments
            0xE000, 0xFFFF, 0, // end codes, pad
            0xE000, 0xFFFF, // start codes
        ];
        let tail: [u16; 4] = [36u16.wrapping_sub(0xE000), 1, 0, 0]; // deltas, range offsets
        for w in words.iter().chain(tail.iter()) {
            font.extend_from_slice(&w.to_be_bytes());
        }
        let tables = u16::from_be_bytes([font[4], font[5]]) as usize;
        let rec = (0..tables)
            .map(|i| 12 + i * 16)
            .find(|&r| &font[r..r + 4] == b"cmap")
            .unwrap();
        font[rec + 8..rec + 12].copy_from_slice(&cmap_at.to_be_bytes());
        font[rec + 12..rec + 16].copy_from_slice(&44u32.to_be_bytes());
        font
    }

    fn custom_font(family: &str, bytes: &[u8]) -> CustomFontPayload {
        CustomFontPayload {
            family: family.to_string(),
            weight: 400,
            weight_max: None,
            italic: false,
            base64: base64::engine::general_purpose::STANDARD.encode(bytes),
            unicode_ranges: Vec::new(),
        }
    }

    #[test]
    fn repro_warns_once_with_code_points_and_family() {
        for pdfa in [false, true] {
            let out = render(REPRO, pdfa);
            assert_eq!(out.warnings.len(), 1);
            assert_eq!(out.warnings[0].code, "missing_glyph");
            let msg = &out.warnings[0].message;
            assert!(msg.contains("U+2713, U+2605, U+4E2D (font-family: serif)"), "{msg}");
            assert_eq!(msg.contains("/ActualText"), pdfa, "{msg}");
        }
        assert!(render("<p>Check star caf\u{e9}</p>", false).warnings.is_empty());
    }

    #[test]
    fn pdfa_replaces_notdef_and_keeps_the_original_text() {
        assert_eq!(shown_glyphs(&render(REPRO, false).pdf).iter().filter(|&&g| g == 0).count(), 3);
        for tagged in [true, false] {
            let mut req = request(REPRO, true);
            req.tagged = tagged;
            let pdf = render_document_with_warnings(&req).unwrap().pdf;
            assert!(!shown_glyphs(&pdf).contains(&0));
            let content = text_streams(&pdf).concat();
            for original in ["FEFF2713", "FEFF2605", "FEFF4E2D"] {
                assert!(content.contains(original), "{original} missing in {content}");
            }
        }
    }

    #[test]
    fn pdfua_replaces_notdef_too() {
        let req = RenderRequest {
            html: REPRO.to_string(),
            metadata: Some(PdfMetadataInput {
                pdfua: Some(true),
                ..PdfMetadataInput::default()
            }),
            ..RenderRequest::default()
        };
        let out = render_document_with_warnings(&req).unwrap();
        assert!(!shown_glyphs(&out.pdf).contains(&0));
        assert!(out.warnings[0].message.contains("PDF/UA"));
    }

    #[test]
    fn pdfa_has_no_notdef_on_any_text_path() {
        for html in [
            // Letter-spacing, synthetic bold and italic.
            "<p style='letter-spacing:2px'>a \u{2713} b</p><p style='font:italic bold 16px serif'>\u{2713}</p>",
            // HarfBuzz path: RTL, combining marks, emoji sequences, OpenType features.
            "<p dir='rtl'>\u{5e9}\u{5dc} \u{2713} abc</p><p>x\u{1ab0} \u{0915}\u{094d}\u{0937}</p>",
            "<p>\u{1f468}\u{200d}\u{1f469} \u{2764}\u{fe0f}</p>",
            "<p style=\"font-feature-settings:'liga' 1\">office \u{2713}</p>",
            "<svg width='200' height='40'><text y='20' stroke='red'>a \u{2713} \u{5d0}</text><text y='30'>\u{5d0}\u{2713}</text></svg>",
            "<input value='\u{2713}'><button>\u{2713}</button><select><option>\u{2713}</option></select><textarea>a\n\u{2713}</textarea>",
            "<style>@page{margin:40px;@top-center{content:'\u{2713}'}}</style><p>x</p>",
        ] {
            let out = assert_no_notdef(html);
            assert_eq!(out.warnings.len(), 1, "{html}");
        }
    }

    #[test]
    fn header_footer_and_fixed_form_xobjects_are_covered() {
        let rows = "<p style='height:60px'>row</p>".repeat(40);
        let html = format!("<div style='position:fixed;top:0'>\u{2713}</div>{rows}");
        let mut req = request(&html, true);
        req.display_header_footer = true;
        req.header_template = "<div>H \u{2605}</div>".to_string();
        req.footer_template = "<div>\u{4e2d} <span class='pageNumber'></span></div>".to_string();
        req.margin_top_px = 48.0;
        req.margin_bottom_px = 48.0;
        let out = render_document_with_warnings(&req).unwrap();
        assert!(!shown_glyphs(&out.pdf).contains(&0));
        let content = text_streams(&out.pdf).concat();
        for original in ["FEFF2713", "FEFF2605", "FEFF4E2D"] {
            assert!(content.contains(original), "{original} missing");
        }
        assert_eq!(out.warnings.len(), 1);
        for cp in ["U+2713", "U+2605", "U+4E2D"] {
            assert_eq!(out.warnings[0].message.matches(cp).count(), 1);
        }
    }

    #[test]
    fn characters_that_draw_nothing_do_not_warn_or_write_notdef() {
        let html = "<p>a\u{200d}b\u{200c}c\u{fe0f}d\u{200e}e\u{202a}f\u{202c}g\u{ad}h\u{feff}i\u{2060}j\u{200b}k</p>\
            <p>l\u{3000}m\u{2003}n\u{205f}o</p><pre>a\tb\nc\u{85}d</pre><textarea>a\tb\u{feff}\u{2060}</textarea>";
        assert!(assert_no_notdef(html).warnings.is_empty());
        assert!(render(html, false).warnings.is_empty());
    }

    #[test]
    fn generated_bullets_never_warn() {
        for style in ["disc", "circle", "square"] {
            let html = format!("<ul style='font-family:sans-serif;list-style-type:{style}'><li>x</li></ul>");
            assert!(assert_no_notdef(&html).warnings.is_empty(), "{style}");
        }
    }

    #[test]
    fn font_without_a_replacement_falls_back_to_an_embedded_one() {
        for html in [
            "<p style='font-family:Icons'>\u{e000} \u{2713} \u{e000}\u{2060}</p>",
            "<p style='font-family:Icons'>\u{e000}\u{301} \u{2713}\u{5d0}</p>",
            "<input style='font-family:Icons' value='\u{e000} \u{2713}'>",
            "<svg width='99' height='40'><text y='20' font-family='Icons'>\u{e000} \u{2713}</text></svg>",
        ] {
            let mut req = request(html, true);
            req.custom_fonts = vec![custom_font("Icons", &icon_font())];
            let out = render_document_with_warnings(&req).unwrap();
            assert!(!shown_glyphs(&out.pdf).contains(&0), "{html}");
            assert_eq!(out.warnings.len(), 1, "{html}");
            assert!(out.warnings[0].message.contains("U+2713"), "{html}");
            assert!(!out.warnings[0].message.contains("U+E000"), "{html}");
        }
    }

    #[test]
    fn replacement_prefers_fffd_and_is_measured() {
        // The unsubsetted Open Sans in the repository has U+FFFD; the embedded subsets do not.
        let bytes = include_bytes!("../../assets/fonts/OpenSans-Regular.ttf");
        let mut fonts = FontRegistry::new();
        fonts.register_bytes("Full", 400, false, bytes);
        let families = ["Full".to_string()];
        let plain = fonts.resolve_cached(&families, 16.0, 400, false);
        assert_eq!(plain.char_glyph_and_width('\u{2713}').0, 0);

        fonts.set_replace_missing(true);
        let cached = fonts.resolve_cached(&families, 16.0, 400, false);
        assert!(!cached.has_glyph('\u{2713}'));
        let fffd = cached.char_glyph_and_width('\u{fffd}');
        assert_ne!(fffd.0, 0);
        assert_eq!(cached.char_glyph_and_width('\u{2713}'), fffd);
        // Shaped text uses the same stand-in and advance.
        let shaped = crate::shaping::shape_run_with_options(
            cached.shape_font().unwrap(),
            16.0,
            "\u{2713}",
            crate::css::Direction::Ltr,
            crate::css::UnicodeBidi::Normal,
            0.0,
            0.0,
            crate::shaping::ShapeOptions {
                replace_missing: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(shaped.missing, ['\u{2713}']);
        assert_eq!(shaped.glyphs[0].glyph_id, fffd.0);
        assert!((shaped.advance_width - fffd.1).abs() < 0.05);
    }

    #[test]
    fn report_is_bounded() {
        let cjk: String = (0x4e00u32..0x4e00 + 5000).filter_map(char::from_u32).collect();
        for html in [format!("<p>{cjk}</p>"), format!("<p dir='rtl'>{cjk}</p>")] {
            let out = render(&html, false);
            assert_eq!(out.warnings.len(), 1);
            let msg = &out.warnings[0].message;
            assert_eq!(msg.matches("U+").count(), MAX_REPORTED_MISSING);
            assert!(msg.contains("and more"));
        }
        let long_family = "f".repeat(5000);
        let html = format!("<p style='font-family:{long_family}'>\u{2713}</p>");
        assert!(render(&html, false).warnings[0].message.len() < 500);
    }
}

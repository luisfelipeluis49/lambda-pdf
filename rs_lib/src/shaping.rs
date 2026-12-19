use rustybuzz::{Direction as HbDirection, Face, UnicodeBuffer};
use unicode_bidi::{BidiInfo, Level};

use crate::css::{Direction, UnicodeBidi};

/// A single positioned glyph produced by HarfBuzz (`rustybuzz`) text shaping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapedGlyph {
    pub glyph_id: u16,
    /// X offset relative to the run's origin, in CSS px.
    pub x_pos: f32,
    /// Y offset relative to the run's baseline (Skia coordinates: +Y is down), in CSS px.
    pub y_pos: f32,
    /// Horizontal advance of this glyph in CSS px.
    pub x_advance: f32,
    /// UTF-8 byte index in the original run text.
    pub cluster: u32,
}

/// Output of shaping a text run with HarfBuzz + UAX #9 BiDi.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapedRun {
    pub glyphs: Vec<ShapedGlyph>,
    pub advance_width: f32,
}

/// Returns `true` if a character belongs to an RTL script, complex shaping script
/// (Indic, Thai, Lao, Tibetan, Myanmar, Khmer, etc.), BiDi control range, or
/// combining mark block that requires HarfBuzz + UAX #9 BiDi shaping.
#[inline]
pub fn is_complex_char(ch: char) -> bool {
    let cp = ch as u32;
    if cp < 0x0300 {
        return false;
    }
    matches!(
        cp,
        // Combining Diacritical Marks
        0x0300..=0x036F
        // Hebrew, Arabic, Syriac, Arabic Supplement, Thaana, NKo, Samaritan, Mandaic,
        // Arabic Extended-B / Extended-A
        | 0x0590..=0x08FF
        // Devanagari, Bengali, Gurmukhi, Gujarati, Oriya, Tamil, Telugu, Kannada,
        // Malayalam, Sinhala, Thai, Lao, Tibetan, Myanmar
        | 0x0900..=0x109F
        // Khmer
        | 0x1780..=0x17FF
        // Combining Diacritical Marks Extended
        | 0x1AB0..=0x1AFF
        // Vedic Extensions
        | 0x1CD0..=0x1CFF
        // Combining Diacritical Marks Supplement
        | 0x1DC0..=0x1DFF
        // Zero-width joiners, BiDi marks/embeddings/overrides/isolates
        | 0x200C..=0x200F
        | 0x202A..=0x202E
        | 0x2066..=0x2069
        // Combining Diacritical Marks for Symbols
        | 0x20D0..=0x20FF
        // Devanagari Extended / Myanmar Extended
        | 0xA8E0..=0xA8FF
        | 0xAA60..=0xAA7F
        // Hebrew & Arabic Presentation Forms-A
        | 0xFB1D..=0xFDFF
        // Combining Half Marks
        | 0xFE20..=0xFE2F
        // Arabic Presentation Forms-B
        | 0xFE70..=0xFEFF
    )
}

/// Fast-path gate: returns `false` for plain LTR ASCII/simple-Latin text so
/// Tiers 1–6 stay on the zero-overhead `[f32; 95]` advance table path.
#[inline]
pub fn needs_complex_shaping(
    text: &str,
    direction: Direction,
    unicode_bidi: UnicodeBidi,
) -> bool {
    if direction == Direction::Rtl || unicode_bidi != UnicodeBidi::Normal {
        return true;
    }
    if text.is_ascii() {
        return false;
    }
    text.chars().any(is_complex_char)
}

/// Shapes a single directional segment with an already-parsed `rustybuzz::Face`,
/// appending positioned glyphs into `out_glyphs` and advancing `*cursor_x`.
#[allow(clippy::too_many_arguments)]
fn shape_segment_into(
    face: &Face<'_>,
    scale: f32,
    text: &str,
    rtl: bool,
    letter_spacing: f32,
    word_spacing: f32,
    cluster_base: u32,
    cursor_x: &mut f32,
    out_glyphs: &mut Vec<ShapedGlyph>,
) {
    if text.is_empty() {
        return;
    }

    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    buffer.set_direction(if rtl {
        HbDirection::RightToLeft
    } else {
        HbDirection::LeftToRight
    });

    let glyph_buffer = rustybuzz::shape(face, &[], buffer);
    let infos = glyph_buffer.glyph_infos();
    let positions = glyph_buffer.glyph_positions();

    let has_ls = letter_spacing.abs() > 0.001;
    let has_ws = word_spacing.abs() > 0.001;
    let bytes = text.as_bytes();
    let mut cursor_y = 0.0f32;

    out_glyphs.reserve(infos.len());
    for (info, pos) in infos.iter().zip(positions.iter()) {
        let x_pos = *cursor_x + (pos.x_offset as f32) * scale;
        // OpenType/HarfBuzz +Y is upward; Skia canvas +Y is downward.
        let y_pos = cursor_y - (pos.y_offset as f32) * scale;
        let mut x_adv = (pos.x_advance as f32) * scale;
        let y_adv = -(pos.y_advance as f32) * scale;

        if has_ls && pos.x_advance != 0 {
            x_adv += letter_spacing;
        }
        if has_ws && bytes.get(info.cluster as usize) == Some(&b' ') {
            x_adv += word_spacing;
        }

        out_glyphs.push(ShapedGlyph {
            glyph_id: info.glyph_id as u16,
            x_pos,
            y_pos,
            x_advance: x_adv,
            cluster: cluster_base + info.cluster,
        });

        *cursor_x += x_adv;
        cursor_y += y_adv;
    }
}

/// Shapes a single already-directional text run using HarfBuzz (`rustybuzz`),
/// applying OpenType GSUB/GPOS features (kerning, ligatures, mark positioning,
/// Arabic joining, Indic/Thai reordering).
pub fn shape_text_harfbuzz(
    font_bytes: &[u8],
    size_px: f32,
    text: &str,
    rtl: bool,
    letter_spacing: f32,
    word_spacing: f32,
) -> Option<ShapedRun> {
    if text.is_empty() {
        return Some(ShapedRun {
            glyphs: Vec::new(),
            advance_width: 0.0,
        });
    }
    let face = Face::from_slice(font_bytes, 0)?;
    let upem = face.units_per_em() as f32;
    if upem <= 0.0 {
        return None;
    }
    let scale = size_px / upem;
    let mut glyphs = Vec::new();
    let mut cursor_x = 0.0f32;
    shape_segment_into(
        &face,
        scale,
        text,
        rtl,
        letter_spacing,
        word_spacing,
        0,
        &mut cursor_x,
        &mut glyphs,
    );
    Some(ShapedRun {
        glyphs,
        advance_width: cursor_x.max(0.0),
    })
}

/// Shapes a text run with full UAX #9 BiDi resolution (`unicode-bidi`) and
/// HarfBuzz (`rustybuzz`) shaping, honoring CSS `direction` and `unicode-bidi`.
pub fn shape_run(
    font_bytes: &[u8],
    size_px: f32,
    text: &str,
    direction: Direction,
    unicode_bidi: UnicodeBidi,
    letter_spacing: f32,
    word_spacing: f32,
) -> Option<ShapedRun> {
    if text.is_empty() {
        return Some(ShapedRun {
            glyphs: Vec::new(),
            advance_width: 0.0,
        });
    }

    let face = Face::from_slice(font_bytes, 0)?;
    let upem = face.units_per_em() as f32;
    if upem <= 0.0 {
        return None;
    }
    let scale = size_px / upem;
    let mut glyphs = Vec::new();
    let mut cursor_x = 0.0f32;

    // `bidi-override` / `isolate-override` force all characters in the run into the
    // explicit `direction` regardless of their intrinsic Unicode BiDi class.
    if matches!(
        unicode_bidi,
        UnicodeBidi::BidiOverride | UnicodeBidi::IsolateOverride
    ) {
        let rtl = direction == Direction::Rtl;
        shape_segment_into(
            &face,
            scale,
            text,
            rtl,
            letter_spacing,
            word_spacing,
            0,
            &mut cursor_x,
            &mut glyphs,
        );
        return Some(ShapedRun {
            glyphs,
            advance_width: cursor_x.max(0.0),
        });
    }

    let default_level = match unicode_bidi {
        UnicodeBidi::Plaintext => None,
        _ => Some(match direction {
            Direction::Ltr => Level::ltr(),
            Direction::Rtl => Level::rtl(),
        }),
    };

    let bidi_info = BidiInfo::new(text, default_level);
    for para in &bidi_info.paragraphs {
        let line = para.range.clone();
        let (levels, visual_runs) = bidi_info.visual_runs(para, line);
        for run_range in visual_runs {
            if run_range.is_empty() {
                continue;
            }
            let run_text = &text[run_range.clone()];
            let is_rtl = levels[run_range.start].is_rtl();
            shape_segment_into(
                &face,
                scale,
                run_text,
                is_rtl,
                letter_spacing,
                word_spacing,
                run_range.start as u32,
                &mut cursor_x,
                &mut glyphs,
            );
        }
    }

    Some(ShapedRun {
        glyphs,
        advance_width: cursor_x.max(0.0),
    })
}

/// Measures the exact HarfBuzz-shaped advance width of `text` in CSS px.
pub fn measure_shaped_width(
    font_bytes: &[u8],
    size_px: f32,
    text: &str,
    direction: Direction,
    unicode_bidi: UnicodeBidi,
    letter_spacing: f32,
    word_spacing: f32,
) -> Option<f32> {
    shape_run(
        font_bytes,
        size_px,
        text,
        direction,
        unicode_bidi,
        letter_spacing,
        word_spacing,
    )
    .map(|r| r.advance_width)
}

/// Computes per-byte resolved UAX #9 BiDi embedding levels for a single line of text.
pub fn compute_line_bidi_levels(
    text: &str,
    direction: Direction,
    unicode_bidi: UnicodeBidi,
) -> Vec<u8> {
    if text.is_empty() {
        return Vec::new();
    }
    if matches!(
        unicode_bidi,
        UnicodeBidi::BidiOverride | UnicodeBidi::IsolateOverride
    ) {
        let lvl = if direction == Direction::Rtl { 1u8 } else { 0u8 };
        return vec![lvl; text.len()];
    }
    let default_level = match unicode_bidi {
        UnicodeBidi::Plaintext => None,
        _ => Some(match direction {
            Direction::Ltr => Level::ltr(),
            Direction::Rtl => Level::rtl(),
        }),
    };
    let bidi_info = BidiInfo::new(text, default_level);
    let mut out = vec![0u8; text.len()];
    for para in &bidi_info.paragraphs {
        let line = para.range.clone();
        let (levels, _) = bidi_info.visual_runs(para, line.clone());
        for i in line {
            if i < levels.len() && i < out.len() {
                out[i] = levels[i].number();
            }
        }
    }
    out
}

/// Applies UAX #9 Rule L2 visual reordering in-place on a slice of `(item, bidi_level)`.
pub fn reorder_bidi_levels<T>(items: &mut [(T, u8)]) {
    if items.len() <= 1 {
        return;
    }
    let mut max_level = 0u8;
    let mut min_odd_level = u8::MAX;
    for &(_, lvl) in items.iter() {
        if lvl > max_level {
            max_level = lvl;
        }
        if (lvl & 1) == 1 && lvl < min_odd_level {
            min_odd_level = lvl;
        }
    }
    if min_odd_level == u8::MAX {
        return;
    }

    let mut level = max_level;
    while level >= min_odd_level {
        let mut i = 0;
        while i < items.len() {
            if items[i].1 >= level {
                let start = i;
                while i < items.len() && items[i].1 >= level {
                    i += 1;
                }
                items[start..i].reverse();
            } else {
                i += 1;
            }
        }
        if level == 0 {
            break;
        }
        level -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fonts::embedded_sans_regular_bytes;
    #[cfg(not(feature = "lite-fonts"))]
    use crate::fonts::embedded_serif_regular_bytes;

    #[test]
    fn needs_complex_shaping_preserves_ascii_ltr_fast_path() {
        assert!(!needs_complex_shaping(
            "Invoice #1042 - Total: $1,250.00",
            Direction::Ltr,
            UnicodeBidi::Normal
        ));
        // Precomposed Latin-1 / common punctuation stays on fast path in LTR normal mode.
        assert!(!needs_complex_shaping(
            "Café — €49.00",
            Direction::Ltr,
            UnicodeBidi::Normal
        ));

        // RTL direction or non-normal unicode-bidi triggers complex shaping.
        assert!(needs_complex_shaping(
            "Hello",
            Direction::Rtl,
            UnicodeBidi::Normal
        ));
        assert!(needs_complex_shaping(
            "Hello",
            Direction::Ltr,
            UnicodeBidi::BidiOverride
        ));

        // Combining marks, Hebrew, Arabic, Devanagari, Thai trigger complex shaping.
        assert!(needs_complex_shaping(
            "cafe\u{0301}",
            Direction::Ltr,
            UnicodeBidi::Normal
        ));
        assert!(needs_complex_shaping(
            "שלום",
            Direction::Ltr,
            UnicodeBidi::Normal
        ));
        assert!(needs_complex_shaping(
            "مرحبا",
            Direction::Ltr,
            UnicodeBidi::Normal
        ));
        assert!(needs_complex_shaping(
            "नमस्ते",
            Direction::Ltr,
            UnicodeBidi::Normal
        ));
        assert!(needs_complex_shaping(
            "สวัสดี",
            Direction::Ltr,
            UnicodeBidi::Normal
        ));
    }

    #[test]
    fn harfbuzz_kerning_and_ligatures_on_embedded_fonts() {
        let size = 32.0;

        #[cfg(not(feature = "lite-fonts"))]
        {
            // LiberationSerif-Regular ships a full GPOS `kern` + `mark` table.
            let serif_bytes = embedded_serif_regular_bytes();

            let shaped_a = shape_text_harfbuzz(&serif_bytes, size, "A", false, 0.0, 0.0).unwrap();
            let shaped_v = shape_text_harfbuzz(&serif_bytes, size, "V", false, 0.0, 0.0).unwrap();
            let shaped_av = shape_text_harfbuzz(&serif_bytes, size, "AV", false, 0.0, 0.0).unwrap();
            let naive_av = shaped_a.advance_width + shaped_v.advance_width;

            assert_eq!(shaped_av.glyphs.len(), 2);
            assert!(
                shaped_av.advance_width < naive_av - 0.1,
                "Expected negative GPOS kerning on 'AV': shaped={} vs naive={}",
                shaped_av.advance_width,
                naive_av
            );

            let shaped_t = shape_text_harfbuzz(&serif_bytes, size, "T", false, 0.0, 0.0).unwrap();
            let shaped_o = shape_text_harfbuzz(&serif_bytes, size, "o", false, 0.0, 0.0).unwrap();
            let shaped_to = shape_text_harfbuzz(&serif_bytes, size, "To", false, 0.0, 0.0).unwrap();
            let naive_to = shaped_t.advance_width + shaped_o.advance_width;

            assert!(
                shaped_to.advance_width < naive_to - 0.1,
                "Expected negative GPOS kerning on 'To': shaped={} vs naive={}",
                shaped_to.advance_width,
                naive_to
            );
        }

        // OpenSans-Regular ships a GSUB `liga` table (e.g., `fi` -> single ligature glyph).
        let sans_bytes = embedded_sans_regular_bytes();
        let shaped_fi = shape_text_harfbuzz(&sans_bytes, size, "fi", false, 0.0, 0.0).unwrap();
        assert_eq!(
            shaped_fi.glyphs.len(),
            1,
            "Expected OpenSans GSUB 'fi' ligature to substitute into 1 glyph, got {:?}",
            shaped_fi.glyphs
        );
    }

    #[test]
    fn harfbuzz_combining_marks_do_not_add_extra_advance() {
        let bytes = embedded_sans_regular_bytes();
        let size = 20.0;

        let plain = shape_run(
            &bytes,
            size,
            "cafe",
            Direction::Ltr,
            UnicodeBidi::Normal,
            0.0,
            0.0,
        )
        .unwrap();
        let decomposed = shape_run(
            &bytes,
            size,
            "cafe\u{0301}",
            Direction::Ltr,
            UnicodeBidi::Normal,
            0.0,
            0.0,
        )
        .unwrap();

        // Combining acute accent (U+0301) attaches to 'e' with ~0 advance width.
        assert!(
            (decomposed.advance_width - plain.advance_width).abs() < 1.0,
            "Combining mark should not add full character advance: decomposed={} vs plain={}",
            decomposed.advance_width,
            plain.advance_width
        );
        assert!(decomposed.glyphs.len() >= 4);
    }

    #[test]
    fn bidi_override_rtl_reverses_visual_glyph_order() {
        let bytes = embedded_sans_regular_bytes();
        let size = 16.0;

        let ltr = shape_run(
            &bytes,
            size,
            "ABC",
            Direction::Ltr,
            UnicodeBidi::Normal,
            0.0,
            0.0,
        )
        .unwrap();
        let rtl_override = shape_run(
            &bytes,
            size,
            "ABC",
            Direction::Rtl,
            UnicodeBidi::BidiOverride,
            0.0,
            0.0,
        )
        .unwrap();

        let ltr_ids: Vec<u16> = ltr.glyphs.iter().map(|g| g.glyph_id).collect();
        let rtl_ids: Vec<u16> = rtl_override.glyphs.iter().map(|g| g.glyph_id).collect();
        let mut expected = ltr_ids.clone();
        expected.reverse();
        assert_eq!(rtl_ids, expected);
        // Visual x positions still progress left-to-right for Skia TextBlob drawing.
        assert!(rtl_override.glyphs[0].x_pos < rtl_override.glyphs[1].x_pos);
        assert!(rtl_override.glyphs[1].x_pos < rtl_override.glyphs[2].x_pos);
    }

    #[test]
    fn bidi_visual_reordering_mixed_rtl_ltr_and_numbers() {
        // Logical RTL paragraph: Hebrew "שלום" + space + "123" + space + "Hello" + space + "עולם"
        let text = "שלום 123 Hello עולם";
        let levels = compute_line_bidi_levels(text, Direction::Rtl, UnicodeBidi::Normal);
        assert_eq!(levels.len(), text.len());

        // Split into homogeneous level slices to inspect visual order via L2.
        let mut spans: Vec<(&str, u8)> = Vec::new();
        let mut start = 0usize;
        for (idx, _) in text.char_indices().skip(1) {
            if levels[idx] != levels[start] {
                spans.push((&text[start..idx], levels[start]));
                start = idx;
            }
        }
        spans.push((&text[start..], levels[start]));
        reorder_bidi_levels(&mut spans);

        let visual_segments: Vec<&str> = spans.iter().map(|(s, _)| *s).collect();
        // In RTL base direction: "עולם" appears on the left, "123 Hello" stays LTR in the middle,
        // and "שלום" appears on the right.
        let pos_olam = visual_segments
            .iter()
            .position(|s| s.contains("עולם"))
            .unwrap();
        let pos_mid = visual_segments
            .iter()
            .position(|s| s.contains("123"))
            .unwrap();
        let pos_shalom = visual_segments
            .iter()
            .position(|s| s.contains("שלום"))
            .unwrap();
        assert!(
            pos_olam < pos_mid && pos_mid < pos_shalom,
            "Unexpected visual order: {:?}",
            visual_segments
        );

        // Also ensure shape_run succeeds without panic on mixed RTL/LTR/numbers.
        let bytes = embedded_sans_regular_bytes();
        let shaped = shape_run(
            &bytes,
            16.0,
            text,
            Direction::Rtl,
            UnicodeBidi::Normal,
            0.0,
            0.0,
        )
        .unwrap();
        assert!(!shaped.glyphs.is_empty());
        assert!(shaped.advance_width > 0.0);
    }
}

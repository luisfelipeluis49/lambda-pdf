use rustybuzz::ttf_parser::Tag;
use rustybuzz::{Direction as HbDirection, Face, Feature, UnicodeBuffer};
use unicode_bidi::{BidiInfo, Level};

use crate::css::{ComputedStyle, Direction, FontKerning, FontVariantNumeric, UnicodeBidi};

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

/// A single monotonic directional segment within a `ShapedRun`, allowing Skia PDF
/// to emit accurate `ToUnicode` CMap / `/ActualText` entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShapedSegment {
    pub glyph_start: u32,
    pub glyph_end: u32,
    pub text_start: u32,
    pub text_end: u32,
    pub is_rtl: bool,
}

/// Output of shaping a text run with HarfBuzz + UAX #9 BiDi.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapedRun {
    pub glyphs: Vec<ShapedGlyph>,
    pub segments: Vec<ShapedSegment>,
    pub advance_width: f32,
}

/// Optional variable-font coordinates and OpenType features passed into HarfBuzz shaping.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShapeOptions<'a> {
    pub variation_wght: Option<f32>,
    pub features: &'a [Feature],
}

/// Builds a `rustybuzz::Feature` list from a `ComputedStyle`'s OpenType properties
/// (`font-kerning`, `font-variant-numeric`, and `font-feature-settings`).
pub fn build_hb_features(style: &ComputedStyle) -> Vec<Feature> {
    if !style.has_opentype_features() {
        return Vec::new();
    }
    let mut features = Vec::new();
    match style.font_kerning {
        FontKerning::None => features.push(Feature::new(Tag::from_bytes(b"kern"), 0, ..)),
        FontKerning::Normal => features.push(Feature::new(Tag::from_bytes(b"kern"), 1, ..)),
        FontKerning::Auto => {}
    }
    let fvn = style.font_variant_numeric.0;
    if (fvn & FontVariantNumeric::TABULAR_NUMS) != 0 {
        features.push(Feature::new(Tag::from_bytes(b"tnum"), 1, ..));
    }
    if (fvn & FontVariantNumeric::PROPORTIONAL_NUMS) != 0 {
        features.push(Feature::new(Tag::from_bytes(b"pnum"), 1, ..));
    }
    if (fvn & FontVariantNumeric::LINING_NUMS) != 0 {
        features.push(Feature::new(Tag::from_bytes(b"lnum"), 1, ..));
    }
    if (fvn & FontVariantNumeric::OLDSTYLE_NUMS) != 0 {
        features.push(Feature::new(Tag::from_bytes(b"onum"), 1, ..));
    }
    if (fvn & FontVariantNumeric::SLASHED_ZERO) != 0 {
        features.push(Feature::new(Tag::from_bytes(b"zero"), 1, ..));
    }
    if let Some(ref ffs) = style.font_feature_settings {
        for &(tag, val) in ffs.iter() {
            features.push(Feature::new(Tag::from_bytes(&tag), val, ..));
        }
    }
    features
}

/// Returns `true` if a character belongs to an RTL script, complex shaping script
/// (Indic, Thai, Lao, Tibetan, Myanmar, Khmer, etc.), BiDi control range, emoji
/// sequence modifier/selector range, or combining mark block that requires HarfBuzz + UAX #9 BiDi shaping.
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
        // Variation Selectors (including emoji VS15/VS16)
        | 0xFE00..=0xFE0F
        // Combining Half Marks
        | 0xFE20..=0xFE2F
        // Arabic Presentation Forms-B
        | 0xFE70..=0xFEFF
        // Regional Indicator Symbols (emoji flag sequences)
        | 0x1F1E6..=0x1F1FF
        // Emoji Fitzpatrick Skin-Tone Modifiers
        | 0x1F3FB..=0x1F3FF
        // Unicode Tag characters (emoji subdivision flag sequences)
        | 0xE0020..=0xE007F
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
/// appending positioned glyphs into `out_glyphs`, recording its monotonic segment,
/// and advancing `*cursor_x`.
#[allow(clippy::too_many_arguments)]
fn shape_segment_into(
    face: &Face<'_>,
    features: &[Feature],
    scale: f32,
    text: &str,
    rtl: bool,
    letter_spacing: f32,
    word_spacing: f32,
    cluster_base: u32,
    cursor_x: &mut f32,
    out_glyphs: &mut Vec<ShapedGlyph>,
    out_segments: &mut Vec<ShapedSegment>,
) {
    if text.is_empty() {
        return;
    }

    let glyph_start = out_glyphs.len() as u32;
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    buffer.set_direction(if rtl {
        HbDirection::RightToLeft
    } else {
        HbDirection::LeftToRight
    });

    let glyph_buffer = rustybuzz::shape(face, features, buffer);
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

    let glyph_end = out_glyphs.len() as u32;
    if glyph_end > glyph_start {
        out_segments.push(ShapedSegment {
            glyph_start,
            glyph_end,
            text_start: cluster_base,
            text_end: cluster_base + text.len() as u32,
            is_rtl: rtl,
        });
    }
}

/// Parses a `rustybuzz::Face` once with optional variable `wght` coordinate applied
/// so callers shaping multiple runs of the same font on a line avoid redundant SFNT parsing.
pub fn create_hb_face<'a>(font_bytes: &'a [u8], variation_wght: Option<f32>) -> Option<Face<'a>> {
    let mut face = Face::from_slice(font_bytes, 0)?;
    if let Some(wght) = variation_wght {
        face.set_variation(Tag::from_bytes(b"wght"), wght);
    }
    if face.units_per_em() == 0 {
        return None;
    }
    Some(face)
}

/// Shapes a single already-directional text run using a pre-parsed `rustybuzz::Face`,
/// applying OpenType GSUB/GPOS features without re-parsing the font binary.
#[allow(clippy::too_many_arguments)]
pub fn shape_text_with_face(
    face: &Face<'_>,
    size_px: f32,
    text: &str,
    rtl: bool,
    letter_spacing: f32,
    word_spacing: f32,
    features: &[Feature],
) -> Option<ShapedRun> {
    if text.is_empty() {
        return Some(ShapedRun {
            glyphs: Vec::new(),
            segments: Vec::new(),
            advance_width: 0.0,
        });
    }
    let upem = face.units_per_em() as f32;
    if upem <= 0.0 {
        return None;
    }
    let scale = size_px / upem;
    let mut glyphs = Vec::new();
    let mut segments = Vec::with_capacity(1);
    let mut cursor_x = 0.0f32;
    shape_segment_into(
        face,
        features,
        scale,
        text,
        rtl,
        letter_spacing,
        word_spacing,
        0,
        &mut cursor_x,
        &mut glyphs,
        &mut segments,
    );
    Some(ShapedRun {
        glyphs,
        segments,
        advance_width: cursor_x.max(0.0),
    })
}

/// Shapes a single already-directional text run using HarfBuzz (`rustybuzz`),
/// applying OpenType GSUB/GPOS features and optional variable-font `wght` coordinates.
#[allow(clippy::too_many_arguments)]
pub fn shape_text_harfbuzz_with_options(
    font_bytes: &[u8],
    size_px: f32,
    text: &str,
    rtl: bool,
    letter_spacing: f32,
    word_spacing: f32,
    opts: ShapeOptions<'_>,
) -> Option<ShapedRun> {
    if text.is_empty() {
        return Some(ShapedRun {
            glyphs: Vec::new(),
            segments: Vec::new(),
            advance_width: 0.0,
        });
    }
    let face = create_hb_face(font_bytes, opts.variation_wght)?;
    shape_text_with_face(
        &face,
        size_px,
        text,
        rtl,
        letter_spacing,
        word_spacing,
        opts.features,
    )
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
    shape_text_harfbuzz_with_options(
        font_bytes,
        size_px,
        text,
        rtl,
        letter_spacing,
        word_spacing,
        ShapeOptions::default(),
    )
}

/// Shapes a text run with full UAX #9 BiDi resolution (`unicode-bidi`) and
/// HarfBuzz (`rustybuzz`) shaping, honoring CSS `direction`, `unicode-bidi`,
/// variable font `wght` axis, and OpenType features.
#[allow(clippy::too_many_arguments)]
pub fn shape_run_with_options(
    font_bytes: &[u8],
    size_px: f32,
    text: &str,
    direction: Direction,
    unicode_bidi: UnicodeBidi,
    letter_spacing: f32,
    word_spacing: f32,
    opts: ShapeOptions<'_>,
) -> Option<ShapedRun> {
    if text.is_empty() {
        return Some(ShapedRun {
            glyphs: Vec::new(),
            segments: Vec::new(),
            advance_width: 0.0,
        });
    }

    let mut face = Face::from_slice(font_bytes, 0)?;
    if let Some(wght) = opts.variation_wght {
        face.set_variation(Tag::from_bytes(b"wght"), wght);
    }
    let upem = face.units_per_em() as f32;
    if upem <= 0.0 {
        return None;
    }
    let scale = size_px / upem;
    let mut glyphs = Vec::new();
    let mut segments = Vec::with_capacity(2);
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
            opts.features,
            scale,
            text,
            rtl,
            letter_spacing,
            word_spacing,
            0,
            &mut cursor_x,
            &mut glyphs,
            &mut segments,
        );
        return Some(ShapedRun {
            glyphs,
            segments,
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
                opts.features,
                scale,
                run_text,
                is_rtl,
                letter_spacing,
                word_spacing,
                run_range.start as u32,
                &mut cursor_x,
                &mut glyphs,
                &mut segments,
            );
        }
    }

    Some(ShapedRun {
        glyphs,
        segments,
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
    shape_run_with_options(
        font_bytes,
        size_px,
        text,
        direction,
        unicode_bidi,
        letter_spacing,
        word_spacing,
        ShapeOptions::default(),
    )
}

/// Measures the exact HarfBuzz-shaped advance width of `text` in CSS px.
#[allow(clippy::too_many_arguments)]
pub fn measure_shaped_width_with_options(
    font_bytes: &[u8],
    size_px: f32,
    text: &str,
    direction: Direction,
    unicode_bidi: UnicodeBidi,
    letter_spacing: f32,
    word_spacing: f32,
    opts: ShapeOptions<'_>,
) -> Option<f32> {
    shape_run_with_options(
        font_bytes,
        size_px,
        text,
        direction,
        unicode_bidi,
        letter_spacing,
        word_spacing,
        opts,
    )
    .map(|r| r.advance_width)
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
    measure_shaped_width_with_options(
        font_bytes,
        size_px,
        text,
        direction,
        unicode_bidi,
        letter_spacing,
        word_spacing,
        ShapeOptions::default(),
    )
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

    #[test]
    fn emoji_sequence_ranges_trigger_complex_shaping() {
        assert!(is_complex_char('\u{FE0F}')); // VS16
        assert!(is_complex_char('\u{1F1FA}')); // Regional Indicator U
        assert!(is_complex_char('\u{1F3FD}')); // Medium Skin Tone
        assert!(is_complex_char('\u{E0067}')); // Tag Latin Small Letter g
        assert!(!is_complex_char('A'));
    }

    #[test]
    fn opentype_feature_settings_and_font_variant_numeric_apply_in_harfbuzz() {
        let mut style = ComputedStyle::default();
        style.font_variant_numeric = FontVariantNumeric(
            FontVariantNumeric::TABULAR_NUMS | FontVariantNumeric::SLASHED_ZERO,
        );
        style.font_feature_settings = Some(std::sync::Arc::from(vec![(*b"liga", 0)]));
        let features = build_hb_features(&style);
        assert_eq!(features.len(), 3);

        // Disabling `liga` via `font-feature-settings: "liga" 0` splits OpenSans `fi` ligature into 2 glyphs!
        let sans_bytes = embedded_sans_regular_bytes();
        let shaped_no_liga = shape_text_harfbuzz_with_options(
            &sans_bytes,
            32.0,
            "fi",
            false,
            0.0,
            0.0,
            ShapeOptions {
                variation_wght: None,
                features: &features,
            },
        )
        .unwrap();
        assert_eq!(
            shaped_no_liga.glyphs.len(),
            2,
            "Expected `liga=0` to disable OpenSans 'fi' ligature"
        );
        assert_eq!(shaped_no_liga.segments.len(), 1);
    }
}

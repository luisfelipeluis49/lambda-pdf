use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use rustybuzz::ttf_parser::{GlyphId, Tag};
use rustybuzz::{
    script, Direction as HbDirection, Face, Feature, GlyphInfo, Script, ShapePlan, UnicodeBuffer,
};
use unicode_bidi::{BidiInfo, Level};

use crate::css::{ComputedStyle, Direction, FontKerning, FontVariantNumeric, UnicodeBidi};
use crate::fonts::replacement_glyph;
use crate::missing_glyph::{absent_kind, AbsentKind, MAX_REPORTED_MISSING};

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
    /// Visible characters the font could not draw (distinct, bounded).
    pub missing: Vec<char>,
}

/// Shape plans kept per font. Documents use a few scripts and feature lists; the bound only
/// matters for one that sets a different `font-feature-settings` on every element.
const MAX_SHAPE_PLANS: usize = 16;

struct PlanEntry {
    direction: HbDirection,
    script: Script,
    features: Box<[Feature]>,
    plan: Rc<ShapePlan>,
}

/// A parsed font with the shape plans built for it. Building a plan costs far more than shaping
/// a word, and text that mixes scripts is shaped in many short pieces.
pub struct ShapeFont<'a> {
    face: Face<'a>,
    plans: RefCell<Vec<PlanEntry>>,
}

impl<'a> ShapeFont<'a> {
    /// Parses `font_bytes`, with an optional variable `wght` coordinate applied.
    pub fn new(font_bytes: &'a [u8], variation_wght: Option<f32>) -> Option<Self> {
        let mut face = Face::from_slice(font_bytes, 0)?;
        if let Some(wght) = variation_wght {
            face.set_variation(Tag::from_bytes(b"wght"), wght);
        }
        (face.units_per_em() > 0).then(|| Self {
            face,
            plans: RefCell::new(Vec::new()),
        })
    }

    fn plan(&self, direction: HbDirection, script: Script, features: &[Feature]) -> Rc<ShapePlan> {
        let mut plans = self.plans.borrow_mut();
        if let Some(i) = plans.iter().position(|e| {
            e.direction == direction && e.script == script && *e.features == *features
        }) {
            // Keep the plans in use at the front.
            plans[..=i].rotate_right(1);
            return Rc::clone(&plans[0].plan);
        }
        // The buffer reports "no script" (digits, punctuation) as unknown.
        let known = (script != script::UNKNOWN).then_some(script);
        let plan = Rc::new(ShapePlan::new(&self.face, direction, known, None, features));
        plans.truncate(MAX_SHAPE_PLANS - 1);
        plans.insert(
            0,
            PlanEntry {
                direction,
                script,
                features: features.into(),
                plan: Rc::clone(&plan),
            },
        );
        plan
    }
}

/// A `ShapeFont` parsed on first use that keeps its font file alive.
#[derive(Default)]
pub struct LazyShapeFont {
    // Borrows from the file next to it, so it must be dropped first (fields drop in order).
    parsed: OnceCell<Option<(ShapeFont<'static>, Arc<Vec<u8>>)>>,
}

impl LazyShapeFont {
    pub fn get(&self, bytes: &Arc<Vec<u8>>, variation_wght: Option<f32>) -> Option<&ShapeFont<'_>> {
        let parsed = self.parsed.get_or_init(|| {
            let owner = Arc::clone(bytes);
            // SAFETY: the bytes live on the heap behind `owner`, which is stored with the font,
            // is dropped after it, and stays shared, so nothing can change them. Callers only get
            // the font for as long as they borrow `self`.
            let slice: &'static [u8] =
                unsafe { std::slice::from_raw_parts(owner.as_ptr(), owner.len()) };
            ShapeFont::new(slice, variation_wght).map(|font| (font, owner))
        });
        parsed.as_ref().map(|(font, _)| font)
    }
}

/// OpenType features and glyph replacement for HarfBuzz shaping.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShapeOptions<'a> {
    pub features: &'a [Feature],
    /// Replace glyph 0 (`.notdef`) with a visible stand-in, as PDF/A requires.
    pub replace_missing: bool,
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

/// Shapes a single directional segment with an already-parsed font,
/// appending positioned glyphs into `out_glyphs`, recording its monotonic segment,
/// and advancing `*cursor_x`.
#[allow(clippy::too_many_arguments)]
fn shape_segment_into(
    font: &ShapeFont<'_>,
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
    replace_missing: bool,
    out_missing: &mut Vec<char>,
) {
    if text.is_empty() {
        return;
    }

    let face = &font.face;
    let glyph_start = out_glyphs.len() as u32;
    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    buffer.guess_segment_properties();
    let direction = if rtl {
        HbDirection::RightToLeft
    } else {
        HbDirection::LeftToRight
    };
    buffer.set_direction(direction);

    let plan = font.plan(direction, buffer.script(), features);
    let glyph_buffer = rustybuzz::shape_with_plan(face, &plan, buffer);
    let infos = glyph_buffer.glyph_infos();
    let positions = glyph_buffer.glyph_positions();

    let has_ls = letter_spacing.abs() > 0.001;
    let has_ws = word_spacing.abs() > 0.001;
    let bytes = text.as_bytes();
    let mut cursor_y = 0.0f32;

    out_glyphs.reserve(infos.len());
    for (i, (info, pos)) in infos.iter().zip(positions.iter()).enumerate() {
        let mut x_pos = *cursor_x + (pos.x_offset as f32) * scale;
        // OpenType/HarfBuzz +Y is upward; Skia canvas +Y is downward.
        let mut y_pos = cursor_y - (pos.y_offset as f32) * scale;
        let mut x_adv = (pos.x_advance as f32) * scale;
        let y_adv = -(pos.y_advance as f32) * scale;

        let mut glyph_id = info.glyph_id as u16;
        if glyph_id == 0 {
            let cluster = cluster_text(text, infos, i, rtl);
            let kind = note_missing(face, cluster, out_missing);
            if replace_missing {
                let (sub_id, sub_adv) = substitute_glyph(face, kind);
                glyph_id = sub_id;
                if let Some(adv) = sub_adv {
                    // Drop offsets meant for a combining mark so nothing overlaps.
                    (x_pos, y_pos) = (*cursor_x, cursor_y);
                    x_adv = adv as f32 * scale;
                }
            }
        }

        if has_ls && pos.x_advance != 0 {
            x_adv += letter_spacing;
        }
        if has_ws && bytes.get(info.cluster as usize) == Some(&b' ') {
            x_adv += word_spacing;
        }

        // A stand-in is only unavailable for invisible characters in a font without a space.
        if glyph_id != 0 || !replace_missing {
            out_glyphs.push(ShapedGlyph {
                glyph_id,
                x_pos,
                y_pos,
                x_advance: x_adv,
                cluster: cluster_base + info.cluster,
            });
        }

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

/// Source text of the cluster that glyph `i` belongs to. HarfBuzz clusters are monotonic, so
/// the cluster ends where the next different one (in logical order) starts.
fn cluster_text<'t>(text: &'t str, infos: &[GlyphInfo], i: usize, rtl: bool) -> &'t str {
    let start = infos[i].cluster;
    let next = if rtl {
        infos[..i].iter().rev().find(|g| g.cluster != start)
    } else {
        infos[i..].iter().find(|g| g.cluster != start)
    };
    let end = next.map_or(text.len(), |g| g.cluster as usize);
    text.get(start as usize..end).unwrap_or("")
}

/// Records the characters behind a glyph 0 and returns how it should be drawn. HarfBuzz
/// composes and decomposes, so only characters the font does not map are to blame.
fn note_missing(face: &Face<'_>, cluster: &str, out_missing: &mut Vec<char>) -> AbsentKind {
    let unmapped = |ch: char| face.glyph_index(ch).is_none();
    // A font can also map a character and then substitute `.notdef` for it.
    let blame_all = !cluster.chars().any(unmapped);
    let mut kind = AbsentKind::Invisible;
    for ch in cluster.chars().filter(|&ch| blame_all || unmapped(ch)) {
        match absent_kind(ch) {
            AbsentKind::Invisible => {}
            AbsentKind::Space => {
                if kind == AbsentKind::Invisible {
                    kind = AbsentKind::Space;
                }
            }
            AbsentKind::Visible => {
                kind = AbsentKind::Visible;
                if out_missing.len() <= MAX_REPORTED_MISSING && !out_missing.contains(&ch) {
                    out_missing.push(ch);
                }
            }
        }
    }
    kind
}

/// `(glyph, advance override in font units)` for a character the font does not have.
fn substitute_glyph(face: &Face<'_>, kind: AbsentKind) -> (u16, Option<u16>) {
    let glyph_for = |ch: char| face.glyph_index(ch).map_or(0, |g| g.0);
    match kind {
        AbsentKind::Invisible => (glyph_for(' '), Some(0)),
        AbsentKind::Space => (glyph_for(' '), None),
        AbsentKind::Visible => {
            let glyph = replacement_glyph(glyph_for);
            (glyph, face.glyph_hor_advance(GlyphId(glyph)))
        }
    }
}

/// Shapes a single already-directional text run using a pre-parsed font,
/// applying OpenType GSUB/GPOS features without re-parsing the font binary.
#[allow(clippy::too_many_arguments)]
pub fn shape_text_with_font(
    font: &ShapeFont<'_>,
    size_px: f32,
    text: &str,
    rtl: bool,
    letter_spacing: f32,
    word_spacing: f32,
    features: &[Feature],
    replace_missing: bool,
) -> Option<ShapedRun> {
    if text.is_empty() {
        return Some(ShapedRun {
            glyphs: Vec::new(),
            segments: Vec::new(),
            advance_width: 0.0,
            missing: Vec::new(),
        });
    }
    let scale = size_px / font.face.units_per_em() as f32;
    let mut glyphs = Vec::new();
    let mut segments = Vec::with_capacity(1);
    let mut cursor_x = 0.0f32;
    let mut missing = Vec::new();
    shape_segment_into(
        font,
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
        replace_missing,
        &mut missing,
    );
    Some(ShapedRun {
        glyphs,
        segments,
        advance_width: cursor_x.max(0.0),
        missing,
    })
}

/// Shapes a text run with full UAX #9 BiDi resolution (`unicode-bidi`) and
/// HarfBuzz (`rustybuzz`) shaping, honoring CSS `direction`, `unicode-bidi`,
/// and OpenType features.
#[allow(clippy::too_many_arguments)]
pub fn shape_run_with_options(
    font: &ShapeFont<'_>,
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
            missing: Vec::new(),
        });
    }

    let scale = size_px / font.face.units_per_em() as f32;
    let mut glyphs = Vec::new();
    let mut segments = Vec::with_capacity(2);
    let mut cursor_x = 0.0f32;
    let mut missing = Vec::new();

    // `bidi-override` / `isolate-override` force all characters in the run into the
    // explicit `direction` regardless of their intrinsic Unicode BiDi class.
    if matches!(
        unicode_bidi,
        UnicodeBidi::BidiOverride | UnicodeBidi::IsolateOverride
    ) {
        let rtl = direction == Direction::Rtl;
        shape_segment_into(
            font,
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
            opts.replace_missing,
            &mut missing,
        );
        return Some(ShapedRun {
            glyphs,
            segments,
            advance_width: cursor_x.max(0.0),
            missing,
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
                font,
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
                opts.replace_missing,
                &mut missing,
            );
        }
    }

    Some(ShapedRun {
        glyphs,
        segments,
        advance_width: cursor_x.max(0.0),
        missing,
    })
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

    fn shape_text_harfbuzz(
        bytes: &[u8],
        size_px: f32,
        text: &str,
        rtl: bool,
        letter_spacing: f32,
        word_spacing: f32,
    ) -> Option<ShapedRun> {
        let font = ShapeFont::new(bytes, None)?;
        shape_text_with_font(&font, size_px, text, rtl, letter_spacing, word_spacing, &[], false)
    }

    fn shape_run(
        bytes: &[u8],
        size_px: f32,
        text: &str,
        direction: Direction,
        unicode_bidi: UnicodeBidi,
        letter_spacing: f32,
        word_spacing: f32,
    ) -> Option<ShapedRun> {
        shape_run_with_options(
            &ShapeFont::new(bytes, None)?,
            size_px,
            text,
            direction,
            unicode_bidi,
            letter_spacing,
            word_spacing,
            ShapeOptions::default(),
        )
    }

    /// `rustybuzz::shape`, which builds a new plan each time, as `(glyph, cluster, advance)`.
    fn shape_without_cache(
        face: &Face<'_>,
        text: &str,
        rtl: bool,
        features: &[Feature],
    ) -> Vec<(u16, u32, i32)> {
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        buffer.set_direction(if rtl {
            HbDirection::RightToLeft
        } else {
            HbDirection::LeftToRight
        });
        let out = rustybuzz::shape(face, features, buffer);
        out.glyph_infos()
            .iter()
            .zip(out.glyph_positions())
            .map(|(i, p)| (i.glyph_id as u16, i.cluster, p.x_advance))
            .collect()
    }

    #[test]
    fn cached_plans_shape_like_new_ones() {
        let sans = include_bytes!("../../assets/fonts/OpenSans-Regular.ttf");
        let mut fonts: Vec<(ShapeFont<'_>, Face<'_>)> = Vec::new();
        for wght in [None, Some(700.0)] {
            let mut face = Face::from_slice(sans, 0).unwrap();
            if let Some(w) = wght {
                face.set_variation(Tag::from_bytes(b"wght"), w);
            }
            fonts.push((ShapeFont::new(sans, wght).unwrap(), face));
        }
        let feature = |tag: &[u8; 4], value| Feature::new(Tag::from_bytes(tag), value, ..);
        let mut lists: Vec<Vec<Feature>> = vec![
            vec![],
            vec![feature(b"kern", 0)],
            vec![feature(b"kern", 1)],
            vec![feature(b"liga", 0)],
            vec![feature(b"kern", 0), feature(b"liga", 0)],
        ];
        // More lists than plans are kept for, so some plans are dropped and built again.
        lists.extend((0..MAX_SHAPE_PLANS as u32).map(|v| vec![feature(b"salt", v)]));
        let texts = ["AV fi To", "123 45", "...", "שלום", "كلمة", "Да", "cafe\u{301} fi", "नमस्ते"];
        for _ in 0..2 {
            for features in &lists {
                for text in texts {
                    for rtl in [false, true] {
                        for (font, face) in &fonts {
                            let run = shape_text_with_font(
                                font, 1000.0, text, rtl, 0.0, 0.0, features, false,
                            )
                            .unwrap();
                            let scale = 1000.0 / face.units_per_em() as f32;
                            let expected = shape_without_cache(face, text, rtl, features);
                            assert_eq!(run.glyphs.len(), expected.len(), "{text}");
                            for (g, (id, cluster, advance)) in run.glyphs.iter().zip(expected) {
                                assert_eq!((g.glyph_id, g.cluster), (id, cluster), "{text}");
                                assert_eq!(g.x_advance, advance as f32 * scale, "{text}");
                            }
                        }
                    }
                }
            }
        }
        assert!(fonts[0].0.plans.borrow().len() <= MAX_SHAPE_PLANS);
    }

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
        let shaped_no_liga = shape_run_with_options(
            &ShapeFont::new(&sans_bytes, None).unwrap(),
            32.0,
            "fi",
            Direction::Ltr,
            UnicodeBidi::Normal,
            0.0,
            0.0,
            ShapeOptions {
                features: &features,
                replace_missing: false,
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

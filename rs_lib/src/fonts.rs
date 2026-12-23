use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use base64::Engine;
use skia_safe::font_arguments::{variation_position, VariationPosition};
use skia_safe::{Font, FontArguments, FontMgr, FourByteTag, Typeface};

use crate::missing_glyph::{absent_kind, AbsentKind, MissingCell};
use crate::request::CustomFontPayload;
use crate::shaping::{LazyShapeFont, ShapeFont};

static SANS_REGULAR_BR: &[u8] = include_bytes!("../../assets/fonts/OpenSans-Regular.ttf.br");
static SANS_BOLD_BR: &[u8] = include_bytes!("../../assets/fonts/OpenSans-Bold.ttf.br");
#[cfg(not(feature = "lite-fonts"))]
static SANS_ITALIC_BR: &[u8] = include_bytes!("../../assets/fonts/OpenSans-Italic.ttf.br");
#[cfg(not(feature = "lite-fonts"))]
static SANS_BOLD_ITALIC_BR: &[u8] =
    include_bytes!("../../assets/fonts/OpenSans-BoldItalic.ttf.br");
#[cfg(not(feature = "lite-fonts"))]
static SERIF_REGULAR_BR: &[u8] =
    include_bytes!("../../assets/fonts/LiberationSerif-Regular.ttf.br");
#[cfg(not(feature = "lite-fonts"))]
static MONO_REGULAR_BR: &[u8] =
    include_bytes!("../../assets/fonts/LiberationMono-Regular.ttf.br");

const WGHT_TAG: FourByteTag = FourByteTag::from_chars('w', 'g', 'h', 't');

thread_local! {
    static FONT_MGR: FontMgr = FontMgr::custom_empty().unwrap_or_else(FontMgr::new);
}

struct EmbeddedFontData {
    typeface: Typeface,
    raw_bytes: Arc<Vec<u8>>,
}

static SANS_REGULAR_TF: OnceLock<EmbeddedFontData> = OnceLock::new();
static SANS_BOLD_TF: OnceLock<EmbeddedFontData> = OnceLock::new();
#[cfg(not(feature = "lite-fonts"))]
static SANS_ITALIC_TF: OnceLock<EmbeddedFontData> = OnceLock::new();
#[cfg(not(feature = "lite-fonts"))]
static SANS_BOLD_ITALIC_TF: OnceLock<EmbeddedFontData> = OnceLock::new();
#[cfg(not(feature = "lite-fonts"))]
static SERIF_REGULAR_TF: OnceLock<EmbeddedFontData> = OnceLock::new();
#[cfg(not(feature = "lite-fonts"))]
static MONO_REGULAR_TF: OnceLock<EmbeddedFontData> = OnceLock::new();

fn load_embedded_font(
    slot: &OnceLock<EmbeddedFontData>,
    br_bytes: &[u8],
    name: &str,
) -> (Typeface, Arc<Vec<u8>>) {
    let data = slot.get_or_init(|| {
        let mut decompressed = Vec::with_capacity(br_bytes.len() * 2);
        let mut reader = Cursor::new(br_bytes);
        brotli_decompressor::BrotliDecompress(&mut reader, &mut decompressed)
            .unwrap_or_else(|e| panic!("Failed to decompress embedded font {name}: {e}"));
        let typeface = FONT_MGR.with(|mgr| {
            mgr.new_from_data(&decompressed, None)
                .unwrap_or_else(|| panic!("Failed to load embedded font {name}"))
        });
        EmbeddedFontData {
            typeface,
            raw_bytes: Arc::new(decompressed),
        }
    });
    (data.typeface.clone(), Arc::clone(&data.raw_bytes))
}

#[cfg(test)]
pub fn embedded_sans_regular_bytes() -> Arc<Vec<u8>> {
    load_embedded_font(&SANS_REGULAR_TF, SANS_REGULAR_BR, "OpenSans-Regular").1
}

#[cfg(all(test, not(feature = "lite-fonts")))]
pub fn embedded_serif_regular_bytes() -> Arc<Vec<u8>> {
    load_embedded_font(
        &SERIF_REGULAR_TF,
        SERIF_REGULAR_BR,
        "LiberationSerif-Regular",
    )
    .1
}

#[inline]
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

#[derive(Clone)]
pub struct CustomFontEntry {
    pub family_lower: String,
    pub weight_min: u16,
    pub weight_max: u16,
    pub italic: bool,
    pub unicode_ranges: Vec<(u32, u32)>,
    pub typeface: Typeface,
    pub raw_bytes: Arc<Vec<u8>>,
    pub has_wght_axis: bool,
    pub wght_min: f32,
    pub wght_max: f32,
    content_hash: u64,
    input_len: usize,
    covers_all_ascii_range: bool,
}

impl CustomFontEntry {
    #[inline]
    pub fn contains_char(&self, cp: u32) -> bool {
        if self.unicode_ranges.is_empty() {
            return true;
        }
        self.unicode_ranges
            .iter()
            .any(|&(lo, hi)| cp >= lo && cp <= hi)
    }

    #[inline]
    pub fn weight_distance(&self, weight: u16) -> u32 {
        if weight >= self.weight_min && weight <= self.weight_max {
            0
        } else if weight < self.weight_min {
            (self.weight_min - weight) as u32
        } else {
            (weight - self.weight_max) as u32
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenericFamily {
    SansSerif,
    Serif,
    Monospace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TypefaceSlot {
    SansRegular,
    SansBold,
    #[cfg(not(feature = "lite-fonts"))]
    SansItalic,
    #[cfg(not(feature = "lite-fonts"))]
    SansBoldItalic,
    #[cfg(not(feature = "lite-fonts"))]
    SerifRegular,
    #[cfg(not(feature = "lite-fonts"))]
    MonoRegular,
    Custom(usize),
}

/// Resolved concrete typeface slot + synthesis/variation parameters for a text run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedFontSlot {
    pub(crate) slot: TypefaceSlot,
    /// Requested weight when the typeface has a variable `wght` axis (0 otherwise).
    pub(crate) weight: u16,
    pub(crate) faux_bold: bool,
    pub(crate) faux_italic: bool,
}

/// Output of itemizing a text run across the CSS font fallback chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextFontRuns {
    /// Entire run is covered by a single font slot (zero heap allocation).
    Single(ResolvedFontSlot),
    /// Run splits into contiguous `(byte_start, byte_end, slot)` sub-runs.
    Multiple(Vec<(usize, usize, ResolvedFontSlot)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct FontCacheKey {
    slot: TypefaceSlot,
    size_bits: u32,
    weight: u16,
    faux_bold: bool,
    faux_italic: bool,
}

pub struct CachedFont {
    pub font: Font,
    raw_bytes: Arc<Vec<u8>>,
    shape_font: LazyShapeFont,
    pub size_px: f32,
    pub slot: ResolvedFontSlot,
    variation_wght: Option<f32>,
    pub faux_bold: bool,
    pub faux_italic: bool,
    pub ascent: f32,
    pub descent: f32,
    pub ascii_glyphs: [u16; 95],
    pub ascii_widths: [f32; 95],
    pub all_ascii_covered: bool,
    pub covers_all_ascii_range: bool,
    /// `(glyph, advance, font has the character)`; the first two are already substituted
    /// when `replace_missing` is set.
    extra_widths: RefCell<HashMap<char, (u16, f32, bool)>>,
    pub replace_missing: bool,
}

impl CachedFont {
    #[allow(clippy::too_many_arguments)]
    fn new(
        typeface: Typeface,
        raw_bytes: Arc<Vec<u8>>,
        size: f32,
        slot: ResolvedFontSlot,
        variation_wght: Option<f32>,
        faux_bold: bool,
        faux_italic: bool,
        covers_all_ascii_range: bool,
        replace_missing: bool,
    ) -> Self {
        let mut font = Font::from_typeface(typeface, size);
        // PDFs are resolution-independent vector documents: use exact unhinted
        // linear design metrics matching PDF `/W` glyph widths (avoids FreeType
        // autohinter pixel-grid rounding mismatches in `pdftotext`).
        font.set_hinting(skia_safe::FontHinting::None);
        font.set_subpixel(true);
        font.set_linear_metrics(true);
        if faux_bold {
            font.set_embolden(true);
        }
        if faux_italic {
            font.set_skew_x(-0.22);
        }
        let (_, metrics) = font.metrics();
        let ascent = (-metrics.ascent).max(size * 0.8);
        let descent = metrics.descent.max(size * 0.2);

        let mut unis = [0i32; 95];
        for (i, u) in unis.iter_mut().enumerate() {
            *u = (32 + i) as i32;
        }
        let mut ascii_glyphs = [0u16; 95];
        font.unichar_to_glyphs(&unis, &mut ascii_glyphs);
        let mut ascii_widths = [0.0f32; 95];
        font.get_widths(&ascii_glyphs, &mut ascii_widths);
        let all_ascii_covered = ascii_glyphs.iter().all(|&g| g != 0);
        if replace_missing && !all_ascii_covered {
            for i in 0..ascii_glyphs.len() {
                if ascii_glyphs[i] == 0 {
                    let ch = (b' ' + i as u8) as char;
                    (ascii_glyphs[i], ascii_widths[i]) =
                        substitute_glyph(&font, ch, ascii_widths[i]);
                }
            }
        }

        Self {
            font,
            raw_bytes,
            shape_font: LazyShapeFont::default(),
            size_px: size,
            slot,
            variation_wght,
            faux_bold,
            faux_italic,
            ascent,
            descent,
            ascii_glyphs,
            ascii_widths,
            all_ascii_covered,
            covers_all_ascii_range,
            extra_widths: RefCell::new(HashMap::new()),
            replace_missing,
        }
    }

    /// The font as HarfBuzz sees it, parsed on first use.
    pub fn shape_font(&self) -> Option<&ShapeFont<'_>> {
        self.shape_font.get(&self.raw_bytes, self.variation_wght)
    }

    #[inline]
    pub fn char_glyph_and_width(&self, ch: char) -> (u16, f32) {
        let code = ch as u32;
        if (32..=126).contains(&code) {
            let idx = (code - 32) as usize;
            return (self.ascii_glyphs[idx], self.ascii_widths[idx]);
        }
        let (glyph, width, _) = self.lookup_extra(ch);
        (glyph, width)
    }

    fn lookup_extra(&self, ch: char) -> (u16, f32, bool) {
        let code = ch as u32;
        if let Some(&entry) = self.extra_widths.borrow().get(&ch) {
            return entry;
        }
        let mut glyph = self.font.unichar_to_glyph(code as i32);
        let mut width = glyph_width(&self.font, glyph);
        let present = glyph != 0;
        if !present && self.replace_missing {
            (glyph, width) = substitute_glyph(&self.font, ch, width);
        }
        let entry = (glyph, width, present);
        self.extra_widths.borrow_mut().insert(ch, entry);
        entry
    }

    /// Whether the font itself maps `ch`, regardless of any PDF/A replacement.
    #[inline]
    pub fn has_glyph(&self, ch: char) -> bool {
        if (' '..='~').contains(&ch) {
            return self.all_ascii_covered || self.font.unichar_to_glyph(ch as i32) != 0;
        }
        self.lookup_extra(ch).2
    }

    pub fn measure_str_fast(&self, text: &str, letter_spacing: f32, word_spacing: f32) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let has_ls = letter_spacing.abs() > 0.001;
        let has_ws = word_spacing.abs() > 0.001;
        let mut total = 0.0f32;
        if text.is_ascii() {
            for &b in text.as_bytes() {
                if (32..=126).contains(&b) {
                    total += self.ascii_widths[(b - 32) as usize];
                } else {
                    total += self.char_glyph_and_width(b as char).1;
                }
                if has_ls {
                    total += letter_spacing;
                }
                if has_ws && b == b' ' {
                    total += word_spacing;
                }
            }
        } else {
            for ch in text.chars() {
                total += self.char_glyph_and_width(ch).1;
                if has_ls {
                    total += letter_spacing;
                }
                if has_ws && ch == ' ' {
                    total += word_spacing;
                }
            }
        }
        total.max(0.0)
    }
}

fn glyph_width(font: &Font, glyph: u16) -> f32 {
    let mut w = [0.0f32; 1];
    font.get_widths(&[glyph], &mut w);
    w[0]
}

/// Visible stand-in for a missing character: U+FFFD, else `?`, else glyph 0.
pub(crate) fn replacement_glyph(glyph_for: impl Fn(char) -> u16) -> u16 {
    match glyph_for('\u{FFFD}') {
        0 => glyph_for('?'),
        g => g,
    }
}

/// `(glyph, advance)` drawn in PDF/A output for a character `font` does not have.
/// The glyph is 0 only when the font has no suitable stand-in.
#[inline(never)]
fn substitute_glyph(font: &Font, ch: char, notdef_width: f32) -> (u16, f32) {
    match absent_kind(ch) {
        AbsentKind::Invisible => (font.unichar_to_glyph(' ' as i32), 0.0),
        AbsentKind::Space => (font.unichar_to_glyph(' ' as i32), notdef_width),
        AbsentKind::Visible => {
            let glyph = replacement_glyph(|c| font.unichar_to_glyph(c as i32));
            (glyph, glyph_width(font, glyph))
        }
    }
}

#[derive(Clone)]
pub struct ResolvedFont {
    pub font: Font,
    pub faux_bold: bool,
    pub faux_italic: bool,
}

const MAX_CUSTOM_FONT_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_DECOMPRESSED_FONT_BYTES: usize = 32 * 1024 * 1024;
const MAX_CUSTOM_FONT_BASE64_LEN: usize = (MAX_CUSTOM_FONT_INPUT_BYTES / 3 + 1) * 4;

fn validate_woff_sfnt_size(bytes: &[u8]) -> bool {
    // Both WOFF 1.0 ("wOFf") and WOFF 2.0 ("wOF2") store big-endian u32
    // `totalSfntSize` at byte offsets 16..20.
    if bytes.len() < 20 {
        return false;
    }
    let total_sfnt_size = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
    total_sfnt_size > 0 && total_sfnt_size <= MAX_DECOMPRESSED_FONT_BYTES
}

#[inline]
fn is_font_ignorable_or_mark(ch: char) -> bool {
    let cp = ch as u32;
    if cp < 0x20 {
        return true;
    }
    matches!(
        cp,
        0x00AD
            | 0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0x20D0..=0x20FF
            | 0xFE00..=0xFE0F
            | 0xFE20..=0xFE2F
            | 0xFEFF
    )
}

fn ranges_cover_printable_ascii(ranges: &[(u32, u32)]) -> bool {
    if ranges.is_empty() {
        return true;
    }
    for cp in 32u32..=126u32 {
        if !ranges.iter().any(|&(lo, hi)| cp >= lo && cp <= hi) {
            return false;
        }
    }
    true
}

pub struct FontRegistry {
    custom: Vec<CustomFontEntry>,
    cache: RefCell<HashMap<FontCacheKey, Rc<CachedFont>>>,
    slot_cache: RefCell<HashMap<u64, (Vec<String>, u16, bool, ResolvedFontSlot)>>,
    replace_missing: bool,
    pub(crate) missing: MissingCell,
}

#[inline]
fn hash_slot_query(families: &[String], weight: u16, italic: bool) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for fam in families {
        for &b in fam.as_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x100000001b3);
    }
    h ^= (weight as u64) | ((italic as u64) << 16);
    h.wrapping_mul(0x100000001b3)
}

impl Default for FontRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl FontRegistry {
    pub fn new() -> Self {
        Self {
            custom: Vec::new(),
            cache: RefCell::new(HashMap::new()),
            slot_cache: RefCell::new(HashMap::new()),
            replace_missing: false,
            missing: MissingCell::default(),
        }
    }

    /// Draws a visible replacement instead of glyph 0 (`.notdef`), as PDF/A requires.
    pub fn set_replace_missing(&mut self, replace: bool) {
        self.replace_missing = replace;
        self.cache.borrow_mut().clear();
    }

    #[inline]
    pub fn replace_missing(&self) -> bool {
        self.replace_missing
    }

    pub fn register_base64(&mut self, family: &str, weight: u16, italic: bool, b64: &str) {
        self.register_base64_full(family, weight, weight, italic, Vec::new(), b64);
    }

    pub fn register_base64_full(
        &mut self,
        family: &str,
        weight_min: u16,
        weight_max: u16,
        italic: bool,
        unicode_ranges: Vec<(u32, u32)>,
        b64: &str,
    ) {
        let decoded = if !b64.bytes().any(|b| b.is_ascii_whitespace()) {
            if b64.len() > MAX_CUSTOM_FONT_BASE64_LEN {
                return;
            }
            base64::engine::general_purpose::STANDARD.decode(b64.as_bytes())
        } else {
            let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
            if clean.len() > MAX_CUSTOM_FONT_BASE64_LEN {
                return;
            }
            base64::engine::general_purpose::STANDARD.decode(clean.as_bytes())
        };
        if let Ok(bytes) = decoded {
            self.register_bytes_full(family, weight_min, weight_max, italic, unicode_ranges, &bytes);
        }
    }

    pub fn register_bytes(&mut self, family: &str, weight: u16, italic: bool, bytes: &[u8]) {
        self.register_bytes_full(family, weight, weight, italic, Vec::new(), bytes);
    }

    pub fn register_bytes_full(
        &mut self,
        family: &str,
        weight_min: u16,
        weight_max: u16,
        italic: bool,
        unicode_ranges: Vec<(u32, u32)>,
        bytes: &[u8],
    ) {
        if bytes.is_empty() || bytes.len() > MAX_CUSTOM_FONT_INPUT_BYTES {
            return;
        }
        let family_lower = normalize_family_name(family);
        if family_lower.is_empty() {
            return;
        }
        let (wmin, wmax) = if weight_min <= weight_max {
            (weight_min, weight_max)
        } else {
            (weight_max, weight_min)
        };
        let content_hash = fnv1a_64(bytes);
        let input_len = bytes.len();

        // Deduplicate identical custom font registrations so inline `data:` `@font-face`
        // entries are never decompressed or loaded into Skia twice.
        if self.custom.iter().any(|c| {
            c.family_lower == family_lower
                && c.weight_min == wmin
                && c.weight_max == wmax
                && c.italic == italic
                && c.unicode_ranges == unicode_ranges
                && c.content_hash == content_hash
                && c.input_len == input_len
        }) {
            return;
        }

        // Automatically decompress WOFF2 ("wOF2") and WOFF1 ("wOFf") web fonts
        // into standard TrueType/OpenType bytes before loading into Skia.
        // Guard against decompression bombs via header `totalSfntSize` (bytes 16..20).
        let owned_bytes: Vec<u8> = if bytes.len() >= 4 && &bytes[0..4] == b"wOF2" {
            if !validate_woff_sfnt_size(bytes) {
                return;
            }
            match wuff::decompress_woff2(bytes) {
                Ok(ttf) if ttf.len() <= MAX_DECOMPRESSED_FONT_BYTES => ttf,
                _ => return,
            }
        } else if bytes.len() >= 4 && &bytes[0..4] == b"wOFf" {
            if !validate_woff_sfnt_size(bytes) {
                return;
            }
            match wuff::decompress_woff1(bytes) {
                Ok(ttf) if ttf.len() <= MAX_DECOMPRESSED_FONT_BYTES => ttf,
                _ => return,
            }
        } else {
            bytes.to_vec()
        };

        let tf = FONT_MGR.with(|mgr| mgr.new_from_data(&owned_bytes, None));
        if let Some(tf) = tf {
            let (has_wght_axis, wght_min, wght_max) = tf
                .variation_design_parameters()
                .and_then(|axes| {
                    axes.into_iter()
                        .find(|a| a.tag == WGHT_TAG)
                        .map(|a| (true, a.min, a.max))
                })
                .unwrap_or((false, wmin as f32, wmax as f32));
            let covers_all_ascii_range = ranges_cover_printable_ascii(&unicode_ranges);
            self.custom.push(CustomFontEntry {
                family_lower,
                weight_min: wmin,
                weight_max: wmax,
                italic,
                unicode_ranges,
                typeface: tf,
                raw_bytes: Arc::new(owned_bytes),
                has_wght_axis,
                wght_min,
                wght_max,
                content_hash,
                input_len,
                covers_all_ascii_range,
            });
            self.cache.borrow_mut().clear();
            self.slot_cache.borrow_mut().clear();
        }
    }

    pub fn register_payloads(&mut self, payloads: &[CustomFontPayload]) {
        for p in payloads {
            let wmax = p.weight_max.unwrap_or(p.weight);
            self.register_base64_full(
                &p.family,
                p.weight,
                wmax,
                p.italic,
                p.unicode_ranges.clone(),
                &p.base64,
            );
        }
    }

    pub fn resolve_cached(
        &self,
        families: &[String],
        size_px: f32,
        weight: u16,
        italic: bool,
    ) -> Rc<CachedFont> {
        let resolved = self.pick_slot(families, weight, italic);
        self.resolve_cached_slot(resolved, size_px)
    }

    pub fn resolve_cached_slot(
        &self,
        resolved: ResolvedFontSlot,
        size_px: f32,
    ) -> Rc<CachedFont> {
        let size = size_px.max(1.0);
        let key = FontCacheKey {
            slot: resolved.slot,
            size_bits: size.to_bits(),
            weight: resolved.weight,
            faux_bold: resolved.faux_bold,
            faux_italic: resolved.faux_italic,
        };

        if let Some(cached) = self.cache.borrow().get(&key) {
            return Rc::clone(cached);
        }

        let mut variation_wght: Option<f32> = None;
        let mut covers_all_ascii_range = true;

        let (tf, raw_bytes) = match resolved.slot {
            TypefaceSlot::SansRegular => {
                load_embedded_font(&SANS_REGULAR_TF, SANS_REGULAR_BR, "OpenSans-Regular")
            }
            TypefaceSlot::SansBold => {
                load_embedded_font(&SANS_BOLD_TF, SANS_BOLD_BR, "OpenSans-Bold")
            }
            #[cfg(not(feature = "lite-fonts"))]
            TypefaceSlot::SansItalic => {
                load_embedded_font(&SANS_ITALIC_TF, SANS_ITALIC_BR, "OpenSans-Italic")
            }
            #[cfg(not(feature = "lite-fonts"))]
            TypefaceSlot::SansBoldItalic => load_embedded_font(
                &SANS_BOLD_ITALIC_TF,
                SANS_BOLD_ITALIC_BR,
                "OpenSans-BoldItalic",
            ),
            #[cfg(not(feature = "lite-fonts"))]
            TypefaceSlot::SerifRegular => load_embedded_font(
                &SERIF_REGULAR_TF,
                SERIF_REGULAR_BR,
                "LiberationSerif-Regular",
            ),
            #[cfg(not(feature = "lite-fonts"))]
            TypefaceSlot::MonoRegular => load_embedded_font(
                &MONO_REGULAR_TF,
                MONO_REGULAR_BR,
                "LiberationMono-Regular",
            ),
            TypefaceSlot::Custom(idx) => {
                let entry = &self.custom[idx];
                covers_all_ascii_range = entry.covers_all_ascii_range;
                let tf = if entry.has_wght_axis && resolved.weight > 0 {
                    let clamped = (resolved.weight as f32).clamp(entry.wght_min, entry.wght_max);
                    variation_wght = Some(clamped);
                    let coords = [variation_position::Coordinate {
                        axis: WGHT_TAG,
                        value: clamped,
                    }];
                    let args = FontArguments::new().set_variation_design_position(
                        VariationPosition {
                            coordinates: &coords,
                        },
                    );
                    entry
                        .typeface
                        .clone_with_arguments(&args)
                        .unwrap_or_else(|| entry.typeface.clone())
                } else {
                    entry.typeface.clone()
                };
                (tf, Arc::clone(&entry.raw_bytes))
            }
        };

        let cached = Rc::new(CachedFont::new(
            tf,
            raw_bytes,
            size,
            resolved,
            variation_wght,
            resolved.faux_bold,
            resolved.faux_italic,
            covers_all_ascii_range,
            self.replace_missing,
        ));
        self.cache.borrow_mut().insert(key, Rc::clone(&cached));
        cached
    }

    #[inline]
    fn make_custom_resolved_slot(&self, idx: usize, weight: u16, italic: bool) -> ResolvedFontSlot {
        let entry = &self.custom[idx];
        let want_bold = weight >= 600;
        let (var_weight, faux_bold) = if entry.has_wght_axis {
            (weight, want_bold && entry.wght_max < 550.0)
        } else {
            (0, want_bold && entry.weight_max < 600)
        };
        let faux_italic = italic && !entry.italic;
        ResolvedFontSlot {
            slot: TypefaceSlot::Custom(idx),
            weight: var_weight,
            faux_bold,
            faux_italic,
        }
    }

    #[inline]
    fn make_generic_resolved_slot(
        generic: GenericFamily,
        weight: u16,
        italic: bool,
    ) -> ResolvedFontSlot {
        let want_bold = weight >= 600;
        #[cfg(not(feature = "lite-fonts"))]
        {
            let (slot, faux_bold, faux_italic) = match generic {
                GenericFamily::SansSerif => match (want_bold, italic) {
                    (false, false) => (TypefaceSlot::SansRegular, false, false),
                    (true, false) => (TypefaceSlot::SansBold, false, false),
                    (false, true) => (TypefaceSlot::SansItalic, false, false),
                    (true, true) => (TypefaceSlot::SansBoldItalic, false, false),
                },
                GenericFamily::Serif => (TypefaceSlot::SerifRegular, want_bold, italic),
                GenericFamily::Monospace => (TypefaceSlot::MonoRegular, want_bold, italic),
            };
            ResolvedFontSlot {
                slot,
                weight: 0,
                faux_bold,
                faux_italic,
            }
        }
        #[cfg(feature = "lite-fonts")]
        {
            let slot = if want_bold {
                TypefaceSlot::SansBold
            } else {
                TypefaceSlot::SansRegular
            };
            match generic {
                GenericFamily::SansSerif | GenericFamily::Serif | GenericFamily::Monospace => {
                    ResolvedFontSlot {
                        slot,
                        weight: 0,
                        faux_bold: false,
                        faux_italic: italic,
                    }
                }
            }
        }
    }

    fn pick_custom_for_family(
        &self,
        trimmed_fam: &str,
        weight: u16,
        italic: bool,
        ch: Option<char>,
    ) -> Option<usize> {
        let mut best: Option<(usize, u32)> = None;
        for (idx, c) in self.custom.iter().enumerate() {
            if !c.family_lower.eq_ignore_ascii_case(trimmed_fam) {
                continue;
            }
            if let Some(target_ch) = ch {
                let cp = target_ch as u32;
                if !c.contains_char(cp) || c.typeface.unichar_to_glyph(cp as i32) == 0 {
                    continue;
                }
            }
            let italic_penalty = if c.italic == italic { 0u32 } else { 1000u32 };
            let weight_diff = c.weight_distance(weight);
            let range_penalty = if ch.is_none()
                && !c.unicode_ranges.is_empty()
                && !(c.contains_char(b' ' as u32) && c.contains_char(b'a' as u32))
            {
                100_000u32
            } else {
                0u32
            };
            let score = range_penalty + italic_penalty + weight_diff;
            // CSS Fonts spec: later-declared `@font-face` wins on equal score / overlapping range.
            if best.is_none_or(|(_, best_score)| score <= best_score) {
                best = Some((idx, score));
            }
        }
        best.map(|(idx, _)| idx)
    }

    fn pick_slot(&self, families: &[String], weight: u16, italic: bool) -> ResolvedFontSlot {
        let query_hash = hash_slot_query(families, weight, italic);
        if let Some((cached_fams, cached_w, cached_it, slot)) =
            self.slot_cache.borrow().get(&query_hash)
        {
            if *cached_w == weight && *cached_it == italic && cached_fams.as_slice() == families {
                return *slot;
            }
        }

        let resolved = self.pick_slot_uncached(families, weight, italic);
        self.slot_cache
            .borrow_mut()
            .insert(query_hash, (families.to_vec(), weight, italic, resolved));
        resolved
    }

    fn pick_slot_uncached(
        &self,
        families: &[String],
        weight: u16,
        italic: bool,
    ) -> ResolvedFontSlot {
        if !self.custom.is_empty() {
            for fam in families {
                let trimmed = trim_family_name(fam);
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(best_idx) = self.pick_custom_for_family(trimmed, weight, italic, None) {
                    return self.make_custom_resolved_slot(best_idx, weight, italic);
                }
            }
        }

        let generic = classify_generic_family(families);
        Self::make_generic_resolved_slot(generic, weight, italic)
    }

    #[inline]
    fn slot_contains_char(&self, slot: TypefaceSlot, cp: u32) -> bool {
        match slot {
            TypefaceSlot::Custom(idx) => self.custom[idx].contains_char(cp),
            _ => true,
        }
    }

    fn embedded_slot_has_glyph(slot: TypefaceSlot, cp: u32) -> bool {
        let tf = match slot {
            TypefaceSlot::SansRegular => {
                load_embedded_font(&SANS_REGULAR_TF, SANS_REGULAR_BR, "OpenSans-Regular").0
            }
            TypefaceSlot::SansBold => {
                load_embedded_font(&SANS_BOLD_TF, SANS_BOLD_BR, "OpenSans-Bold").0
            }
            #[cfg(not(feature = "lite-fonts"))]
            TypefaceSlot::SansItalic => {
                load_embedded_font(&SANS_ITALIC_TF, SANS_ITALIC_BR, "OpenSans-Italic").0
            }
            #[cfg(not(feature = "lite-fonts"))]
            TypefaceSlot::SansBoldItalic => load_embedded_font(
                &SANS_BOLD_ITALIC_TF,
                SANS_BOLD_ITALIC_BR,
                "OpenSans-BoldItalic",
            )
            .0,
            #[cfg(not(feature = "lite-fonts"))]
            TypefaceSlot::SerifRegular => load_embedded_font(
                &SERIF_REGULAR_TF,
                SERIF_REGULAR_BR,
                "LiberationSerif-Regular",
            )
            .0,
            #[cfg(not(feature = "lite-fonts"))]
            TypefaceSlot::MonoRegular => load_embedded_font(
                &MONO_REGULAR_TF,
                MONO_REGULAR_BR,
                "LiberationMono-Regular",
            )
            .0,
            TypefaceSlot::Custom(_) => return false,
        };
        tf.unichar_to_glyph(cp as i32) != 0
    }

    /// Resolves the best concrete font slot for a single character `ch`, walking the ordered
    /// `font-family` list -> matching `unicode-range` custom faces -> embedded generic family
    /// -> remaining embedded faces (`LiberationSerif` provides Hebrew/Cyrillic/Greek coverage!).
    #[inline(never)]
    pub fn resolve_slot_for_char(
        &self,
        ch: char,
        families: &[String],
        weight: u16,
        italic: bool,
        primary: ResolvedFontSlot,
    ) -> ResolvedFontSlot {
        let cp = ch as u32;

        // 1. Walk declared `font-family` list in CSS priority order.
        for fam in families {
            let trimmed = trim_family_name(fam);
            if trimmed.is_empty() {
                continue;
            }
            if !self.custom.is_empty() {
                if let Some(idx) = self.pick_custom_for_family(trimmed, weight, italic, Some(ch)) {
                    return self.make_custom_resolved_slot(idx, weight, italic);
                }
            }
            if let Some(gen) = classify_single_family(trimmed) {
                let candidate = Self::make_generic_resolved_slot(gen, weight, italic);
                if Self::embedded_slot_has_glyph(candidate.slot, cp) {
                    return candidate;
                }
            }
        }

        // 2. Embedded generic family for this element, then remaining embedded faces.
        let primary_generic = classify_generic_family(families);
        let fallback_generics = match primary_generic {
            GenericFamily::SansSerif => [
                GenericFamily::SansSerif,
                GenericFamily::Serif,
                GenericFamily::Monospace,
            ],
            GenericFamily::Serif => [
                GenericFamily::Serif,
                GenericFamily::SansSerif,
                GenericFamily::Monospace,
            ],
            GenericFamily::Monospace => [
                GenericFamily::Monospace,
                GenericFamily::SansSerif,
                GenericFamily::Serif,
            ],
        };
        for gen in fallback_generics {
            let candidate = Self::make_generic_resolved_slot(gen, weight, italic);
            if candidate.slot != primary.slot && Self::embedded_slot_has_glyph(candidate.slot, cp) {
                return candidate;
            }
        }

        // 3. No font has it. PDF/A output needs a stand-in glyph, which icon and subset
        // fonts may lack; the embedded faces always have one.
        if self.replace_missing {
            if let TypefaceSlot::Custom(idx) = primary.slot {
                let tf = &self.custom[idx].typeface;
                let glyph_for = |c: char| tf.unichar_to_glyph(c as i32);
                if glyph_for(' ') == 0 || replacement_glyph(glyph_for) == 0 {
                    return Self::make_generic_resolved_slot(primary_generic, weight, italic);
                }
            }
        }

        primary
    }

    /// Itemizes `text` into contiguous runs sharing the same resolved font slot.
    /// Plain ASCII runs covered by the primary font take an O(1) zero-allocation fast path.
    pub fn itemize_text(
        &self,
        text: &str,
        families: &[String],
        size_px: f32,
        weight: u16,
        italic: bool,
    ) -> TextFontRuns {
        let primary_cached = self.resolve_cached(families, size_px, weight, italic);
        let primary = primary_cached.slot;
        if text.is_empty() {
            return TextFontRuns::Single(primary);
        }

        // O(1) fast path for plain ASCII runs fully covered by the primary font.
        if text.is_ascii()
            && primary_cached.all_ascii_covered
            && primary_cached.covers_all_ascii_range
        {
            return TextFontRuns::Single(primary);
        }

        let mut runs: Option<Vec<(usize, usize, ResolvedFontSlot)>> = None;
        let mut cur_slot: Option<ResolvedFontSlot> = None;
        let mut run_start = 0usize;

        for (byte_idx, ch) in text.char_indices() {
            if is_font_ignorable_or_mark(ch) {
                // Keep combining marks & format controls attached to their base character's font.
                continue;
            }
            let cp = ch as u32;
            let slot = if self.slot_contains_char(primary.slot, cp)
                && primary_cached.has_glyph(ch)
            {
                primary
            } else {
                self.resolve_slot_for_char(ch, families, weight, italic, primary)
            };

            match cur_slot {
                None => {
                    cur_slot = Some(slot);
                }
                Some(prev) if prev == slot => {}
                Some(prev) => {
                    let vec = runs.get_or_insert_with(|| Vec::with_capacity(4));
                    vec.push((run_start, byte_idx, prev));
                    run_start = byte_idx;
                    cur_slot = Some(slot);
                }
            }
        }

        let final_slot = cur_slot.unwrap_or(primary);
        if let Some(mut vec) = runs {
            if run_start < text.len() {
                vec.push((run_start, text.len(), final_slot));
            }
            TextFontRuns::Multiple(vec)
        } else {
            TextFontRuns::Single(final_slot)
        }
    }

    pub fn resolve(
        &self,
        families: &[String],
        size_px: f32,
        weight: u16,
        italic: bool,
    ) -> ResolvedFont {
        let cached = self.resolve_cached(families, size_px, weight, italic);
        ResolvedFont {
            font: cached.font.clone(),
            faux_bold: cached.faux_bold,
            faux_italic: cached.faux_italic,
        }
    }
}

#[inline]
fn trim_family_name(name: &str) -> &str {
    name.trim().trim_matches(|c| c == '"' || c == '\'').trim()
}

pub fn normalize_family_name(name: &str) -> String {
    trim_family_name(name).to_ascii_lowercase()
}

#[inline]
fn eq_any_ascii_ci(s: &str, candidates: &[&str]) -> bool {
    candidates.iter().any(|c| s.eq_ignore_ascii_case(c))
}

fn classify_single_family(trimmed: &str) -> Option<GenericFamily> {
    const MONO: &[&str] = &[
        "monospace",
        "ui-monospace",
        "courier",
        "courier new",
        "consolas",
        "menlo",
        "monaco",
        "fira code",
        "jetbrains mono",
        "source code pro",
        "liberation mono",
        "dejavu sans mono",
        "sfmono-regular",
    ];
    const SERIF: &[&str] = &[
        "serif",
        "ui-serif",
        "times",
        "times new roman",
        "georgia",
        "garamond",
        "palatino",
        "cambria",
        "liberation serif",
        "merriweather",
        "playfair display",
    ];
    const SANS: &[&str] = &[
        "sans-serif",
        "ui-sans-serif",
        "system-ui",
        "-apple-system",
        "blinkmacsystemfont",
        "arial",
        "helvetica",
        "helvetica neue",
        "roboto",
        "inter",
        "open sans",
        "segoe ui",
        "verdana",
        "tahoma",
        "liberation sans",
        "noto sans",
    ];

    if eq_any_ascii_ci(trimmed, MONO) {
        return Some(GenericFamily::Monospace);
    }
    if eq_any_ascii_ci(trimmed, SERIF) {
        return Some(GenericFamily::Serif);
    }
    if eq_any_ascii_ci(trimmed, SANS) {
        return Some(GenericFamily::SansSerif);
    }
    None
}

pub fn classify_generic_family(families: &[String]) -> GenericFamily {
    for fam in families {
        let trimmed = trim_family_name(fam);
        if let Some(gen) = classify_single_family(trimmed) {
            return gen;
        }
    }
    GenericFamily::SansSerif
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_font_resolution_all_styles_succeed() {
        let reg = FontRegistry::new();
        for family in ["sans-serif", "serif", "monospace"] {
            let fams = vec![family.to_string()];
            for (weight, italic) in [(400, false), (700, false), (400, true), (700, true)] {
                let resolved = reg.resolve_cached(&fams, 16.0, weight, italic);
                assert!(resolved.measure_str_fast("Hello", 0.0, 0.0) > 0.0);

                #[cfg(feature = "lite-fonts")]
                {
                    assert!(!resolved.faux_bold, "lite-fonts uses real OpenSans-Bold");
                    assert_eq!(
                        resolved.faux_italic, italic,
                        "lite-fonts synthesizes faux italic for italic styles"
                    );
                }
            }
        }
    }

    #[test]
    fn rejects_oversized_woff2_and_woff1_total_sfnt_size() {
        let mut reg = FontRegistry::new();

        // Crafted WOFF2 header with totalSfntSize = 64 MiB (> 32 MiB cap).
        let mut woff2_bomb = vec![0u8; 48];
        woff2_bomb[0..4].copy_from_slice(b"wOF2");
        woff2_bomb[16..20].copy_from_slice(&(64u32 * 1024 * 1024).to_be_bytes());
        assert!(!validate_woff_sfnt_size(&woff2_bomb));
        reg.register_bytes("BombWoff2", 400, false, &woff2_bomb);
        assert!(reg.custom.is_empty(), "oversized WOFF2 must be rejected");

        // Crafted WOFF1 header with totalSfntSize = 100 MiB (> 32 MiB cap).
        let mut woff1_bomb = vec![0u8; 44];
        woff1_bomb[0..4].copy_from_slice(b"wOFf");
        woff1_bomb[16..20].copy_from_slice(&(100u32 * 1024 * 1024).to_be_bytes());
        assert!(!validate_woff_sfnt_size(&woff1_bomb));
        reg.register_bytes("BombWoff1", 400, false, &woff1_bomb);
        assert!(reg.custom.is_empty(), "oversized WOFF1 must be rejected");

        // Truncated WOFF2 header (< 20 bytes) and zero totalSfntSize are also rejected.
        assert!(!validate_woff_sfnt_size(b"wOF2\x00\x00"));
        let mut zero_sfnt = vec![0u8; 48];
        zero_sfnt[0..4].copy_from_slice(b"wOF2");
        assert!(!validate_woff_sfnt_size(&zero_sfnt));

        // Valid size within 32 MiB passes the header pre-check.
        let mut ok_hdr = vec![0u8; 48];
        ok_hdr[0..4].copy_from_slice(b"wOF2");
        ok_hdr[16..20].copy_from_slice(&(1024u32 * 1024).to_be_bytes());
        assert!(validate_woff_sfnt_size(&ok_hdr));

        // Raw font > 16 MiB is rejected before touching Skia/wuff.
        let oversized_raw = vec![0u8; MAX_CUSTOM_FONT_INPUT_BYTES + 1];
        reg.register_bytes("TooBig", 400, false, &oversized_raw);
        assert!(reg.custom.is_empty());
    }

    #[test]
    fn unicode_range_multi_subset_prevents_cyrillic_shadowing_latin() {
        let mut reg = FontRegistry::new();
        let bold_bytes = load_embedded_font(&SANS_BOLD_TF, SANS_BOLD_BR, "OpenSans-Bold").1;
        let regular_bytes = embedded_sans_regular_bytes();

        // Register `cyrillic-ext` FIRST (index 0) and `latin` SECOND (index 1), just like Google Fonts CSS2!
        reg.register_bytes_full(
            "GoogleSans",
            400,
            400,
            false,
            vec![(0x0460, 0x052F)],
            &bold_bytes,
        );
        reg.register_bytes_full(
            "GoogleSans",
            400,
            400,
            false,
            vec![(0x0000, 0x00FF)],
            &regular_bytes,
        );
        // Re-registering identical entry is deduplicated.
        reg.register_bytes_full(
            "GoogleSans",
            400,
            400,
            false,
            vec![(0x0000, 0x00FF)],
            &regular_bytes,
        );
        assert_eq!(reg.custom.len(), 2, "identical font entry must be deduplicated");

        let fams = vec!["GoogleSans".to_string(), "sans-serif".to_string()];
        // Primary resolution picks `latin` (index 1), NOT `cyrillic-ext` (index 0).
        let primary = reg.resolve_cached(&fams, 16.0, 400, false);
        assert_eq!(primary.slot.slot, TypefaceSlot::Custom(1));

        // Pure ASCII resolves to `latin` (index 1).
        match reg.itemize_text("Hello World", &fams, 16.0, 400, false) {
            TextFontRuns::Single(slot) => assert_eq!(slot.slot, TypefaceSlot::Custom(1)),
            other => panic!("expected Single(Custom(1)), got {:?}", other),
        }

        // Mixed ASCII + Cyrillic-ext (`\u{0462}` Yat) splits cleanly across subsets!
        match reg.itemize_text("Hi \u{0490}", &fams, 16.0, 400, false) {
            TextFontRuns::Multiple(runs) => {
                assert_eq!(runs.len(), 2);
                assert_eq!(runs[0].2.slot, TypefaceSlot::Custom(1));
                assert_eq!(runs[1].2.slot, TypefaceSlot::Custom(0));
            }
            other => panic!("expected Multiple runs across latin + cyrillic-ext, got {:?}", other),
        }
    }

    #[cfg(not(feature = "lite-fonts"))]
    #[test]
    fn fallback_itemization_splits_mixed_latin_and_hebrew_without_tofu() {
        let reg = FontRegistry::new();
        let fams = vec!["sans-serif".to_string()];

        // Combining marks stay attached to their base character's font.
        match reg.itemize_text("cafe\u{0301}", &fams, 16.0, 400, false) {
            TextFontRuns::Single(slot) => assert_eq!(slot.slot, TypefaceSlot::SansRegular),
            other => panic!("combining mark should stay in SansRegular, got {:?}", other),
        }

        // OpenSans lacks Hebrew while embedded LiberationSerif covers Hebrew (`U+0590..=U+05FF`).
        let text = "Order #42 שלום";
        match reg.itemize_text(text, &fams, 16.0, 400, false) {
            TextFontRuns::Multiple(runs) => {
                assert_eq!(runs.len(), 2, "expected Latin + Hebrew split, got {:?}", runs);
                assert_eq!(&text[runs[0].0..runs[0].1], "Order #42 ");
                assert_eq!(runs[0].2.slot, TypefaceSlot::SansRegular);
                assert_eq!(&text[runs[1].0..runs[1].1], "שלום");
                assert_eq!(runs[1].2.slot, TypefaceSlot::SerifRegular);
                let serif = reg.resolve_cached_slot(runs[1].2, 16.0);
                for ch in "שלום".chars() {
                    assert_ne!(
                        serif.char_glyph_and_width(ch).0,
                        0,
                        "Hebrew char '{}' must resolve to non-zero glyph",
                        ch
                    );
                }
            }
            other => panic!("expected Multiple runs for mixed Latin+Hebrew, got {:?}", other),
        }
    }
}

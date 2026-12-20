use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use base64::Engine;
use skia_safe::{Font, FontMgr, Typeface};

use crate::request::CustomFontPayload;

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

#[derive(Clone)]
pub struct CustomFontEntry {
    pub family_lower: String,
    pub weight: u16,
    pub italic: bool,
    pub typeface: Typeface,
    pub raw_bytes: Arc<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenericFamily {
    SansSerif,
    Serif,
    Monospace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum TypefaceSlot {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct FontCacheKey {
    slot: TypefaceSlot,
    size_bits: u32,
    faux_bold: bool,
    faux_italic: bool,
}

pub struct CachedFont {
    pub font: Font,
    pub raw_bytes: Arc<Vec<u8>>,
    pub size_px: f32,
    pub faux_bold: bool,
    pub faux_italic: bool,
    pub ascent: f32,
    pub descent: f32,
    pub ascii_glyphs: [u16; 95],
    pub ascii_widths: [f32; 95],
    extra_widths: RefCell<HashMap<char, (u16, f32)>>,
}

impl CachedFont {
    fn new(
        typeface: Typeface,
        raw_bytes: Arc<Vec<u8>>,
        size: f32,
        faux_bold: bool,
        faux_italic: bool,
    ) -> Self {
        let mut font = Font::from_typeface(typeface, size);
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

        Self {
            font,
            raw_bytes,
            size_px: size,
            faux_bold,
            faux_italic,
            ascent,
            descent,
            ascii_glyphs,
            ascii_widths,
            extra_widths: RefCell::new(HashMap::new()),
        }
    }

    #[inline]
    pub fn char_glyph_and_width(&self, ch: char) -> (u16, f32) {
        let code = ch as u32;
        if (32..=126).contains(&code) {
            let idx = (code - 32) as usize;
            return (self.ascii_glyphs[idx], self.ascii_widths[idx]);
        }
        if let Some(&entry) = self.extra_widths.borrow().get(&ch) {
            return entry;
        }
        let glyph = self.font.unichar_to_glyph(code as i32);
        let mut w = [0.0f32; 1];
        self.font.get_widths(&[glyph], &mut w);
        let entry = (glyph, w[0]);
        self.extra_widths.borrow_mut().insert(ch, entry);
        entry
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

pub struct FontRegistry {
    custom: Vec<CustomFontEntry>,
    cache: RefCell<HashMap<FontCacheKey, Rc<CachedFont>>>,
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
        }
    }

    pub fn register_base64(&mut self, family: &str, weight: u16, italic: bool, b64: &str) {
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
            self.register_bytes(family, weight, italic, &bytes);
        }
    }

    pub fn register_bytes(&mut self, family: &str, weight: u16, italic: bool, bytes: &[u8]) {
        if bytes.is_empty() || bytes.len() > MAX_CUSTOM_FONT_INPUT_BYTES {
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
            self.custom.push(CustomFontEntry {
                family_lower: normalize_family_name(family),
                weight,
                italic,
                typeface: tf,
                raw_bytes: Arc::new(owned_bytes),
            });
            self.cache.borrow_mut().clear();
        }
    }

    pub fn register_payloads(&mut self, payloads: &[CustomFontPayload]) {
        for p in payloads {
            self.register_base64(&p.family, p.weight, p.italic, &p.base64);
        }
    }

    pub fn resolve_cached(
        &self,
        families: &[String],
        size_px: f32,
        weight: u16,
        italic: bool,
    ) -> Rc<CachedFont> {
        let want_bold = weight >= 600;
        let size = size_px.max(1.0);

        let (slot, faux_bold, faux_italic) = self.pick_slot(families, weight, want_bold, italic);

        let key = FontCacheKey {
            slot,
            size_bits: size.to_bits(),
            faux_bold,
            faux_italic,
        };

        if let Some(cached) = self.cache.borrow().get(&key) {
            return Rc::clone(cached);
        }

        let (tf, raw_bytes) = match slot {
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
            TypefaceSlot::Custom(idx) => (
                self.custom[idx].typeface.clone(),
                Arc::clone(&self.custom[idx].raw_bytes),
            ),
        };

        let cached = Rc::new(CachedFont::new(tf, raw_bytes, size, faux_bold, faux_italic));
        self.cache.borrow_mut().insert(key, Rc::clone(&cached));
        cached
    }

    fn pick_slot(
        &self,
        families: &[String],
        weight: u16,
        want_bold: bool,
        italic: bool,
    ) -> (TypefaceSlot, bool, bool) {
        // 1. Check custom registered fonts first, in family list priority order.
        if !self.custom.is_empty() {
            for fam in families {
                let trimmed = trim_family_name(fam);
                if trimmed.is_empty() {
                    continue;
                }
                let mut best: Option<(usize, u32)> = None;
                for (idx, c) in self.custom.iter().enumerate() {
                    if c.family_lower.eq_ignore_ascii_case(trimmed) {
                        let italic_penalty = if c.italic == italic { 0u32 } else { 1000u32 };
                        let weight_diff = (c.weight as i32 - weight as i32).unsigned_abs();
                        let score = italic_penalty + weight_diff;
                        if best.is_none_or(|(_, best_score)| score < best_score) {
                            best = Some((idx, score));
                        }
                    }
                }
                if let Some((best_idx, _)) = best {
                    let entry = &self.custom[best_idx];
                    let faux_bold = want_bold && entry.weight < 600;
                    let faux_italic = italic && !entry.italic;
                    return (TypefaceSlot::Custom(best_idx), faux_bold, faux_italic);
                }
            }
        }

        // 2. Map to embedded generic family.
        let generic = classify_generic_family(families);
        #[cfg(not(feature = "lite-fonts"))]
        {
            match generic {
                GenericFamily::SansSerif => match (want_bold, italic) {
                    (false, false) => (TypefaceSlot::SansRegular, false, false),
                    (true, false) => (TypefaceSlot::SansBold, false, false),
                    (false, true) => (TypefaceSlot::SansItalic, false, false),
                    (true, true) => (TypefaceSlot::SansBoldItalic, false, false),
                },
                GenericFamily::Serif => (TypefaceSlot::SerifRegular, want_bold, italic),
                GenericFamily::Monospace => (TypefaceSlot::MonoRegular, want_bold, italic),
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
                    (slot, false, italic)
                }
            }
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

pub fn classify_generic_family(families: &[String]) -> GenericFamily {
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

    for fam in families {
        let trimmed = trim_family_name(fam);
        if eq_any_ascii_ci(trimmed, MONO) {
            return GenericFamily::Monospace;
        }
        if eq_any_ascii_ci(trimmed, SERIF) {
            return GenericFamily::Serif;
        }
        if eq_any_ascii_ci(trimmed, SANS) {
            return GenericFamily::SansSerif;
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
}

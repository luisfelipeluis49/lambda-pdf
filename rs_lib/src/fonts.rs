use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

use base64::Engine;
use skia_safe::{Font, FontMgr, Typeface};

use crate::request::CustomFontPayload;

static SANS_REGULAR: &[u8] = include_bytes!("../../assets/fonts/OpenSans-Regular.ttf");
static SANS_BOLD: &[u8] = include_bytes!("../../assets/fonts/OpenSans-Bold.ttf");
static SANS_ITALIC: &[u8] = include_bytes!("../../assets/fonts/OpenSans-Italic.ttf");
static SANS_BOLD_ITALIC: &[u8] = include_bytes!("../../assets/fonts/OpenSans-BoldItalic.ttf");
static SERIF_REGULAR: &[u8] = include_bytes!("../../assets/fonts/LiberationSerif-Regular.ttf");
static SERIF_BOLD: &[u8] = include_bytes!("../../assets/fonts/LiberationSerif-Bold.ttf");
static MONO_REGULAR: &[u8] = include_bytes!("../../assets/fonts/LiberationMono-Regular.ttf");

thread_local! {
    static FONT_MGR: FontMgr = FontMgr::custom_empty().unwrap_or_else(FontMgr::new);
}

static SANS_REGULAR_TF: OnceLock<Typeface> = OnceLock::new();
static SANS_BOLD_TF: OnceLock<Typeface> = OnceLock::new();
static SANS_ITALIC_TF: OnceLock<Typeface> = OnceLock::new();
static SANS_BOLD_ITALIC_TF: OnceLock<Typeface> = OnceLock::new();
static SERIF_REGULAR_TF: OnceLock<Typeface> = OnceLock::new();
static SERIF_BOLD_TF: OnceLock<Typeface> = OnceLock::new();
static MONO_REGULAR_TF: OnceLock<Typeface> = OnceLock::new();

fn load_embedded_tf(slot: &OnceLock<Typeface>, bytes: &[u8], name: &str) -> Typeface {
    slot.get_or_init(|| {
        FONT_MGR.with(|mgr| {
            mgr.new_from_data(bytes, None)
                .unwrap_or_else(|| panic!("Failed to load embedded font {name}"))
        })
    })
    .clone()
}

#[derive(Clone)]
pub struct CustomFontEntry {
    pub family_lower: String,
    pub weight: u16,
    pub italic: bool,
    pub typeface: Typeface,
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
    SansItalic,
    SansBoldItalic,
    SerifRegular,
    SerifBold,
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
    pub faux_bold: bool,
    pub faux_italic: bool,
    pub ascent: f32,
    pub descent: f32,
    pub ascii_glyphs: [u16; 95],
    pub ascii_widths: [f32; 95],
    extra_widths: RefCell<HashMap<char, (u16, f32)>>,
}

impl CachedFont {
    fn new(typeface: Typeface, size: f32, faux_bold: bool, faux_italic: bool) -> Self {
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
            base64::engine::general_purpose::STANDARD.decode(b64.as_bytes())
        } else {
            let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
            base64::engine::general_purpose::STANDARD.decode(clean.as_bytes())
        };
        if let Ok(bytes) = decoded {
            self.register_bytes(family, weight, italic, &bytes);
        }
    }

    pub fn register_bytes(&mut self, family: &str, weight: u16, italic: bool, bytes: &[u8]) {
        // Automatically decompress WOFF2 ("wOF2") and WOFF1 ("wOFf") web fonts
        // into standard TrueType/OpenType bytes before loading into Skia.
        let decoded_owned: Vec<u8>;
        let font_bytes: &[u8] = if bytes.len() >= 4 && &bytes[0..4] == b"wOF2" {
            match wuff::decompress_woff2(bytes) {
                Ok(ttf) => {
                    decoded_owned = ttf;
                    &decoded_owned
                }
                Err(_) => return,
            }
        } else if bytes.len() >= 4 && &bytes[0..4] == b"wOFf" {
            match wuff::decompress_woff1(bytes) {
                Ok(ttf) => {
                    decoded_owned = ttf;
                    &decoded_owned
                }
                Err(_) => return,
            }
        } else {
            bytes
        };

        let tf = FONT_MGR.with(|mgr| mgr.new_from_data(font_bytes, None));
        if let Some(tf) = tf {
            self.custom.push(CustomFontEntry {
                family_lower: normalize_family_name(family),
                weight,
                italic,
                typeface: tf,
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

        let tf = match slot {
            TypefaceSlot::SansRegular => {
                load_embedded_tf(&SANS_REGULAR_TF, SANS_REGULAR, "OpenSans-Regular")
            }
            TypefaceSlot::SansBold => {
                load_embedded_tf(&SANS_BOLD_TF, SANS_BOLD, "OpenSans-Bold")
            }
            TypefaceSlot::SansItalic => {
                load_embedded_tf(&SANS_ITALIC_TF, SANS_ITALIC, "OpenSans-Italic")
            }
            TypefaceSlot::SansBoldItalic => load_embedded_tf(
                &SANS_BOLD_ITALIC_TF,
                SANS_BOLD_ITALIC,
                "OpenSans-BoldItalic",
            ),
            TypefaceSlot::SerifRegular => {
                load_embedded_tf(&SERIF_REGULAR_TF, SERIF_REGULAR, "LiberationSerif-Regular")
            }
            TypefaceSlot::SerifBold => {
                load_embedded_tf(&SERIF_BOLD_TF, SERIF_BOLD, "LiberationSerif-Bold")
            }
            TypefaceSlot::MonoRegular => {
                load_embedded_tf(&MONO_REGULAR_TF, MONO_REGULAR, "LiberationMono-Regular")
            }
            TypefaceSlot::Custom(idx) => self.custom[idx].typeface.clone(),
        };

        let cached = Rc::new(CachedFont::new(tf, size, faux_bold, faux_italic));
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
        match generic {
            GenericFamily::SansSerif => match (want_bold, italic) {
                (false, false) => (TypefaceSlot::SansRegular, false, false),
                (true, false) => (TypefaceSlot::SansBold, false, false),
                (false, true) => (TypefaceSlot::SansItalic, false, false),
                (true, true) => (TypefaceSlot::SansBoldItalic, false, false),
            },
            GenericFamily::Serif => match (want_bold, italic) {
                (false, false) => (TypefaceSlot::SerifRegular, false, false),
                (true, false) => (TypefaceSlot::SerifBold, false, false),
                (false, true) => (TypefaceSlot::SerifRegular, false, true),
                (true, true) => (TypefaceSlot::SerifBold, false, true),
            },
            GenericFamily::Monospace => (TypefaceSlot::MonoRegular, want_bold, italic),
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

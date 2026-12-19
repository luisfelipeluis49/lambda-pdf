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

struct EmbeddedFonts {
    sans_regular: Typeface,
    sans_bold: Typeface,
    sans_italic: Typeface,
    sans_bold_italic: Typeface,
    serif_regular: Typeface,
    serif_bold: Typeface,
    mono_regular: Typeface,
}

static EMBEDDED: OnceLock<EmbeddedFonts> = OnceLock::new();

fn load_embedded() -> &'static EmbeddedFonts {
    EMBEDDED.get_or_init(|| {
        let mgr = FontMgr::new();
        let load = |bytes: &[u8], name: &str| {
            mgr.new_from_data(bytes, None)
                .unwrap_or_else(|| panic!("Failed to load embedded font {name}"))
        };
        EmbeddedFonts {
            sans_regular: load(SANS_REGULAR, "OpenSans-Regular"),
            sans_bold: load(SANS_BOLD, "OpenSans-Bold"),
            sans_italic: load(SANS_ITALIC, "OpenSans-Italic"),
            sans_bold_italic: load(SANS_BOLD_ITALIC, "OpenSans-BoldItalic"),
            serif_regular: load(SERIF_REGULAR, "LiberationSerif-Regular"),
            serif_bold: load(SERIF_BOLD, "LiberationSerif-Bold"),
            mono_regular: load(MONO_REGULAR, "LiberationMono-Regular"),
        }
    })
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

#[derive(Clone)]
pub struct ResolvedFont {
    pub font: Font,
    pub faux_bold: bool,
    pub faux_italic: bool,
}

pub struct FontRegistry {
    custom: Vec<CustomFontEntry>,
}

impl FontRegistry {
    pub fn new() -> Self {
        // Ensure embedded fonts are initialized eagerly once.
        let _ = load_embedded();
        Self { custom: Vec::new() }
    }

    pub fn register_base64(&mut self, family: &str, weight: u16, italic: bool, b64: &str) {
        let clean: String = b64.chars().filter(|c| !c.is_whitespace()).collect();
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&clean) {
            self.register_bytes(family, weight, italic, &bytes);
        }
    }

    pub fn register_bytes(&mut self, family: &str, weight: u16, italic: bool, bytes: &[u8]) {
        let mgr = FontMgr::new();
        if let Some(tf) = mgr.new_from_data(bytes, None) {
            self.custom.push(CustomFontEntry {
                family_lower: normalize_family_name(family),
                weight,
                italic,
                typeface: tf,
            });
        }
    }

    pub fn register_payloads(&mut self, payloads: &[CustomFontPayload]) {
        for p in payloads {
            self.register_base64(&p.family, p.weight, p.italic, &p.base64);
        }
    }

    pub fn resolve(&self, families: &[String], size_px: f32, weight: u16, italic: bool) -> ResolvedFont {
        let emb = load_embedded();
        let want_bold = weight >= 600;
        let size = size_px.max(1.0);

        // 1. Check custom registered fonts first, in family list priority order.
        for fam in families {
            let norm = normalize_family_name(fam);
            if norm.is_empty() {
                continue;
            }
            let candidates: Vec<&CustomFontEntry> = self
                .custom
                .iter()
                .filter(|c| c.family_lower == norm)
                .collect();
            if !candidates.is_empty() {
                let best = candidates
                    .into_iter()
                    .min_by_key(|c| {
                        let italic_penalty = if c.italic == italic { 0u32 } else { 1000u32 };
                        let weight_diff = (c.weight as i32 - weight as i32).unsigned_abs();
                        italic_penalty + weight_diff
                    })
                    .unwrap();
                let mut font = Font::from_typeface(best.typeface.clone(), size);
                let faux_bold = want_bold && best.weight < 600;
                let faux_italic = italic && !best.italic;
                if faux_bold {
                    font.set_embolden(true);
                }
                if faux_italic {
                    font.set_skew_x(-0.22);
                }
                return ResolvedFont {
                    font,
                    faux_bold,
                    faux_italic,
                };
            }
        }

        // 2. Map to embedded generic family.
        let generic = classify_generic_family(families);
        let (tf, faux_bold, faux_italic) = match generic {
            GenericFamily::SansSerif => match (want_bold, italic) {
                (false, false) => (emb.sans_regular.clone(), false, false),
                (true, false) => (emb.sans_bold.clone(), false, false),
                (false, true) => (emb.sans_italic.clone(), false, false),
                (true, true) => (emb.sans_bold_italic.clone(), false, false),
            },
            GenericFamily::Serif => match (want_bold, italic) {
                (false, false) => (emb.serif_regular.clone(), false, false),
                (true, false) => (emb.serif_bold.clone(), false, false),
                (false, true) => (emb.serif_regular.clone(), false, true),
                (true, true) => (emb.serif_bold.clone(), false, true),
            },
            GenericFamily::Monospace => {
                (emb.mono_regular.clone(), want_bold, italic)
            }
        };

        let mut font = Font::from_typeface(tf, size);
        if faux_bold {
            font.set_embolden(true);
        }
        if faux_italic {
            font.set_skew_x(-0.22);
        }
        ResolvedFont {
            font,
            faux_bold,
            faux_italic,
        }
    }
}

pub fn normalize_family_name(name: &str) -> String {
    name.trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim()
        .to_ascii_lowercase()
}

pub fn classify_generic_family(families: &[String]) -> GenericFamily {
    for fam in families {
        let n = normalize_family_name(fam);
        match n.as_str() {
            "monospace" | "ui-monospace" | "courier" | "courier new" | "consolas" | "menlo"
            | "monaco" | "fira code" | "jetbrains mono" | "source code pro"
            | "liberation mono" | "dejavu sans mono" | "sfmono-regular" => {
                return GenericFamily::Monospace;
            }
            "serif" | "ui-serif" | "times" | "times new roman" | "georgia" | "garamond"
            | "palatino" | "cambria" | "liberation serif" | "merriweather" | "playfair display" => {
                return GenericFamily::Serif;
            }
            "sans-serif" | "ui-sans-serif" | "system-ui" | "-apple-system" | "blinkmacsystemfont"
            | "arial" | "helvetica" | "helvetica neue" | "roboto" | "inter" | "open sans"
            | "segoe ui" | "verdana" | "tahoma" | "liberation sans" | "noto sans" => {
                return GenericFamily::SansSerif;
            }
            _ => {}
        }
    }
    GenericFamily::SansSerif
}

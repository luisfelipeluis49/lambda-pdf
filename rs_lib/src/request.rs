use std::collections::HashMap;
use serde::de;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaFeatureInput {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomFontPayload {
    pub family: String,
    #[serde(default = "default_weight")]
    pub weight: u16,
    #[serde(default)]
    pub weight_max: Option<u16>,
    #[serde(default)]
    pub italic: bool,
    pub base64: String,
    #[serde(default)]
    pub unicode_ranges: Vec<(u32, u32)>,
}

/// PDF/A conformance level (`false` / omitted -> `None`, `true` / `"2b"` -> `PdfA2b`, `"3b"` -> `PdfA3b`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PdfALevel {
    #[default]
    None,
    PdfA2b,
    PdfA3b,
}

impl PdfALevel {
    pub fn is_enabled(self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn is_3b(self) -> bool {
        matches!(self, Self::PdfA3b)
    }
}

impl<'de> Deserialize<'de> for PdfALevel {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct PdfAVisitor;
        impl<'de> de::Visitor<'de> for PdfAVisitor {
            type Value = PdfALevel;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a boolean or \"2b\" / \"3b\"")
            }

            fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
                Ok(if v { PdfALevel::PdfA2b } else { PdfALevel::None })
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                if v.eq_ignore_ascii_case("2b") {
                    Ok(PdfALevel::PdfA2b)
                } else if v.eq_ignore_ascii_case("3b") {
                    Ok(PdfALevel::PdfA3b)
                } else {
                    Err(E::custom(format!("unsupported pdfa level: {v}")))
                }
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(PdfALevel::None)
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(PdfALevel::None)
            }
        }
        deserializer.deserialize_any(PdfAVisitor)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfMetadataInput {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub keywords: Option<String>,
    #[serde(default)]
    pub creator: Option<String>,
    #[serde(default)]
    pub pdfa: Option<PdfALevel>,
    #[serde(default)]
    pub pdfua: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfAttachmentInput {
    pub name: String,
    pub base64: String,
    #[serde(default = "default_mime_type")]
    pub mime_type: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default = "default_relationship")]
    pub relationship: String,
}

fn default_mime_type() -> String {
    "application/octet-stream".to_string()
}

fn default_relationship() -> String {
    "Alternative".to_string()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfEncryptionInput {
    #[serde(default)]
    pub user_password: String,
    #[serde(default)]
    pub owner_password: String,
    /// `"none"`, `"low"`, or `"high"`
    #[serde(default = "default_printing")]
    pub printing: String,
    #[serde(default)]
    pub modifying: bool,
    #[serde(default)]
    pub copying: bool,
    #[serde(default)]
    pub annotating: bool,
    /// Optional hex-encoded CSPRNG seed (64 bytes = 128 hex chars) supplied by JS WebCrypto.
    #[serde(default)]
    pub random_seed_hex: Option<String>,
}

fn default_printing() -> String {
    "high".to_string()
}

fn default_weight() -> u16 {
    400
}

fn default_scale() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_media_type() -> String {
    "print".to_string()
}

fn default_viewport_width() -> f32 {
    800.0
}

fn default_viewport_height() -> f32 {
    600.0
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderRequest {
    pub html: String,
    #[serde(default = "default_letter_w")]
    pub width_px: f32,
    #[serde(default = "default_letter_h")]
    pub height_px: f32,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default)]
    pub margin_top_px: f32,
    #[serde(default)]
    pub margin_right_px: f32,
    #[serde(default)]
    pub margin_bottom_px: f32,
    #[serde(default)]
    pub margin_left_px: f32,
    #[serde(default)]
    pub print_background: bool,
    #[serde(default)]
    pub omit_background: bool,
    #[serde(default)]
    pub prefer_css_page_size: bool,
    #[serde(default)]
    pub landscape: bool,
    #[serde(default)]
    pub has_explicit_size: bool,
    #[serde(default)]
    pub page_ranges: String,
    #[serde(default)]
    pub display_header_footer: bool,
    #[serde(default)]
    pub header_template: String,
    #[serde(default)]
    pub footer_template: String,
    #[serde(default = "default_true")]
    pub tagged: bool,
    #[serde(default)]
    pub outline: bool,
    #[serde(default = "default_media_type")]
    pub media_type: String,
    #[serde(default)]
    pub media_features: Vec<MediaFeatureInput>,
    #[serde(default = "default_viewport_width")]
    pub viewport_width_px: f32,
    #[serde(default = "default_viewport_height")]
    pub viewport_height_px: f32,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub date_str: String,
    #[serde(default)]
    pub extra_css: Vec<String>,
    #[serde(default)]
    pub images: HashMap<String, String>,
    #[serde(default)]
    pub custom_fonts: Vec<CustomFontPayload>,
    #[serde(default)]
    pub metadata: Option<PdfMetadataInput>,
    #[serde(default)]
    pub image_quality: Option<i32>,
    #[serde(default)]
    pub max_image_dpi: Option<f32>,
    #[serde(default)]
    pub attachments: Vec<PdfAttachmentInput>,
    #[serde(default)]
    pub encryption: Option<PdfEncryptionInput>,
    #[serde(default)]
    pub reserve_signature: bool,
    #[serde(default)]
    pub signature_contents_bytes: Option<usize>,
}

fn default_letter_w() -> f32 {
    816.0 // 8.5in * 96dpi
}

fn default_letter_h() -> f32 {
    1056.0 // 11in * 96dpi
}

impl Default for RenderRequest {
    fn default() -> Self {
        Self {
            html: String::new(),
            width_px: default_letter_w(),
            height_px: default_letter_h(),
            scale: 1.0,
            margin_top_px: 0.0,
            margin_right_px: 0.0,
            margin_bottom_px: 0.0,
            margin_left_px: 0.0,
            print_background: false,
            omit_background: false,
            prefer_css_page_size: false,
            landscape: false,
            has_explicit_size: false,
            page_ranges: String::new(),
            display_header_footer: false,
            header_template: String::new(),
            footer_template: String::new(),
            tagged: true,
            outline: false,
            media_type: default_media_type(),
            media_features: Vec::new(),
            viewport_width_px: default_viewport_width(),
            viewport_height_px: default_viewport_height(),
            url: String::new(),
            date_str: String::new(),
            extra_css: Vec::new(),
            images: HashMap::new(),
            custom_fonts: Vec::new(),
            metadata: None,
            image_quality: None,
            max_image_dpi: None,
            attachments: Vec::new(),
            encryption: None,
            reserve_signature: false,
            signature_contents_bytes: None,
        }
    }
}

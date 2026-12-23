pub mod css;
pub mod ffi;
pub mod fonts;
pub mod html;
pub mod inline;
pub mod layout;
pub mod missing_glyph;
#[cfg(test)]
mod nbsp_tests;
pub mod paginate;
pub mod pdf_post;
pub mod render;
pub mod request;
pub mod shaping;
pub mod svg;
pub mod table_overflow;

use crate::render::{render_document, render_owned_document, RenderOutput};
use crate::request::RenderRequest;

/// Renders a PDF from a structured `RenderRequest`.
pub fn render_pdf(req: &RenderRequest) -> Result<Vec<u8>, String> {
    render_document(req)
}

/// Renders a PDF from a JSON-serialized `RenderRequest` (used by the Wasm C ABI).
pub fn render_pdf_from_json(json_str: &str) -> Result<Vec<u8>, String> {
    render_pdf_from_json_with_warnings(json_str).map(|out| out.pdf)
}

/// Same as [`render_pdf_from_json`], also returning the non-fatal warnings of this render.
pub fn render_pdf_from_json_with_warnings(json_str: &str) -> Result<RenderOutput, String> {
    let req: RenderRequest = serde_json::from_str(json_str)
        .map_err(|e| format!("Failed to parse render request JSON: {e}"))?;
    render_owned_document(req)
}

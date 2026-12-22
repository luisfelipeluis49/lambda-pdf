pub mod css;
pub mod ffi;
pub mod fonts;
pub mod html;
pub mod inline;
pub mod layout;
#[cfg(test)]
mod nbsp_tests;
pub mod paginate;
pub mod pdf_post;
pub mod render;
pub mod request;
pub mod shaping;
pub mod svg;

use crate::render::render_document;
use crate::request::RenderRequest;

/// Renders a PDF from a structured `RenderRequest`.
pub fn render_pdf(req: &RenderRequest) -> Result<Vec<u8>, String> {
    render_document(req)
}

/// Renders a PDF from a JSON-serialized `RenderRequest` (used by the Wasm C ABI).
pub fn render_pdf_from_json(json_str: &str) -> Result<Vec<u8>, String> {
    let req: RenderRequest = serde_json::from_str(json_str)
        .map_err(|e| format!("Failed to parse render request JSON: {e}"))?;
    render_document(&req)
}

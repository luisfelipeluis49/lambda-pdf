//! Optional native cdylib bridge for `@pdfs/lambda-pdf`.
//!
//! Exposes both:
//! - A safe Rust / N-API-ready entry point ([`render_pdf_native`]) directly
//!   wrapping [`lambda_pdf_rs::render_pdf_from_json`].
//! - A zero-dependency C ABI ([`lambda_pdf_native_render`] and
//!   [`lambda_pdf_native_free`]) suitable for Node.js N-API / `koffi`,
//!   `Deno.dlopen`, `bun:ffi`, or C/C++ hosts.

use std::mem::ManuallyDrop;

/// Result buffer returned by [`lambda_pdf_native_render`].
///
/// - `status == 0`: `ptr[..len]` contains the rendered PDF bytes.
/// - `status != 0`: `ptr[..len]` contains a UTF-8 error message.
///
/// Callers MUST release the returned buffer by passing this struct back to
/// [`lambda_pdf_native_free`].
#[repr(C)]
pub struct LambdaPdfNativeResult {
    /// `0` on success, `1` on error.
    pub status: i32,
    /// Pointer to heap-allocated output bytes (PDF bytes or UTF-8 error text).
    pub ptr: *mut u8,
    /// Number of valid bytes starting at `ptr`.
    pub len: usize,
    /// Original Rust `Vec<u8>` capacity required to free `ptr` safely.
    pub cap: usize,
}

impl LambdaPdfNativeResult {
    fn from_vec(status: i32, bytes: Vec<u8>) -> Self {
        let mut bytes = ManuallyDrop::new(bytes);
        Self {
            status,
            ptr: bytes.as_mut_ptr(),
            len: bytes.len(),
            cap: bytes.capacity(),
        }
    }

    fn err(message: &str) -> Self {
        Self::from_vec(1, message.as_bytes().to_vec())
    }
}

/// N-API-ready Rust wrapper that renders a JSON-serialized `RenderRequest`
/// directly on native CPU/Skia without WebAssembly overhead.
pub fn render_pdf_native(request_json: &str) -> Result<Vec<u8>, String> {
    lambda_pdf_rs::render_pdf_from_json(request_json)
}

/// Renders a UTF-8 JSON `RenderRequest` buffer into a PDF using native Skia.
///
/// Always free the returned [`LambdaPdfNativeResult`] with
/// [`lambda_pdf_native_free`].
///
/// # Safety
/// - `req_ptr` must be valid for reads of `req_len` bytes (or null when
///   `req_len == 0`).
/// - The memory referenced by `req_ptr[..req_len]` must not be mutated for the
///   duration of this call.
#[no_mangle]
pub unsafe extern "C" fn lambda_pdf_native_render(
    req_ptr: *const u8,
    req_len: usize,
) -> LambdaPdfNativeResult {
    if req_ptr.is_null() || req_len == 0 {
        return LambdaPdfNativeResult::err("Empty render request buffer");
    }

    // SAFETY: Caller guarantees `req_ptr` is readable for `req_len` bytes.
    let slice = std::slice::from_raw_parts(req_ptr, req_len);
    let json_str = match std::str::from_utf8(slice) {
        Ok(s) => s,
        Err(e) => {
            return LambdaPdfNativeResult::err(&format!("Invalid UTF-8 in render request: {e}"));
        }
    };

    match render_pdf_native(json_str) {
        Ok(pdf_bytes) => LambdaPdfNativeResult::from_vec(0, pdf_bytes),
        Err(msg) => LambdaPdfNativeResult::err(&msg),
    }
}

/// Releases the heap buffer owned by a [`LambdaPdfNativeResult`] previously
/// returned by [`lambda_pdf_native_render`].
///
/// # Safety
/// - `result` must have been produced by [`lambda_pdf_native_render`] and must
///   not have been freed previously.
#[no_mangle]
pub unsafe extern "C" fn lambda_pdf_native_free(result: LambdaPdfNativeResult) {
    if !result.ptr.is_null() && result.cap > 0 {
        // SAFETY: `ptr`, `len`, and `cap` originate from `Vec<u8>` via `ManuallyDrop`.
        let _ = Vec::from_raw_parts(result.ptr, result.len, result.cap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_wrapper_and_c_abi_render_valid_pdf() {
        let req_json = r#"{"html":"<h1>Native Skia PDF</h1>"}"#;

        let direct = render_pdf_native(req_json).expect("direct native render failed");
        assert!(direct.starts_with(b"%PDF-"));

        unsafe {
            let res = lambda_pdf_native_render(req_json.as_ptr(), req_json.len());
            assert_eq!(res.status, 0);
            assert!(!res.ptr.is_null());
            assert!(res.len > 400);
            let out = std::slice::from_raw_parts(res.ptr, res.len);
            assert!(out.starts_with(b"%PDF-"));
            lambda_pdf_native_free(res);
        }
    }
}

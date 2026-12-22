use std::cell::RefCell;

use crate::render_pdf_from_json_with_warnings;

const MAX_REQUEST_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
struct FfiState {
    result: Vec<u8>,
    error: Vec<u8>,
    /// JSON array of `{ code, message }`, empty when the last render had no warnings.
    warnings: Vec<u8>,
}

thread_local! {
    static STATE: RefCell<FfiState> = RefCell::new(FfiState::default());
}

#[no_mangle]
pub extern "C" fn lambda_pdf_alloc(size: usize) -> *mut u8 {
    if size > MAX_REQUEST_BYTES {
        return std::ptr::null_mut();
    }
    let mut buf = Vec::<u8>::with_capacity(size);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

#[no_mangle]
pub unsafe extern "C" fn lambda_pdf_dealloc(ptr: *mut u8, size: usize) {
    if !ptr.is_null() && size > 0 {
        let _ = Vec::from_raw_parts(ptr, 0, size);
    }
}

/// Renders a JSON-encoded `RenderRequest` into a PDF.
/// Returns `0` on success (result accessible via `lambda_pdf_result_ptr/len`),
/// or `1` on error (UTF-8 message accessible via `lambda_pdf_error_ptr/len`).
#[no_mangle]
pub unsafe extern "C" fn lambda_pdf_render(req_ptr: *const u8, req_len: usize) -> i32 {
    if req_ptr.is_null() || req_len == 0 {
        set_error("Empty render request buffer");
        return 1;
    }
    if req_len > MAX_REQUEST_BYTES {
        set_error("Render request exceeds maximum allowed size (64 MiB)");
        return 1;
    }
    let slice = std::slice::from_raw_parts(req_ptr, req_len);
    let json_str = match std::str::from_utf8(slice) {
        Ok(s) => s,
        Err(e) => {
            set_error(&format!("Invalid UTF-8 in render request: {e}"));
            return 1;
        }
    };

    match render_pdf_from_json_with_warnings(json_str) {
        Ok(out) => {
            let warnings = if out.warnings.is_empty() {
                Vec::new()
            } else {
                serde_json::to_vec(&out.warnings).unwrap_or_default()
            };
            STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.error.clear();
                st.result = out.pdf;
                st.warnings = warnings;
            });
            0
        }
        Err(msg) => {
            set_error(&msg);
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn lambda_pdf_result_ptr() -> *const u8 {
    STATE.with(|cell| cell.borrow().result.as_ptr())
}

#[no_mangle]
pub extern "C" fn lambda_pdf_result_len() -> usize {
    STATE.with(|cell| cell.borrow().result.len())
}

#[no_mangle]
pub extern "C" fn lambda_pdf_error_ptr() -> *const u8 {
    STATE.with(|cell| cell.borrow().error.as_ptr())
}

#[no_mangle]
pub extern "C" fn lambda_pdf_error_len() -> usize {
    STATE.with(|cell| cell.borrow().error.len())
}

/// UTF-8 JSON array of `{ "code", "message" }` warnings from the last successful render.
/// The length is `0` when there were none.
#[no_mangle]
pub extern "C" fn lambda_pdf_warnings_ptr() -> *const u8 {
    STATE.with(|cell| cell.borrow().warnings.as_ptr())
}

#[no_mangle]
pub extern "C" fn lambda_pdf_warnings_len() -> usize {
    STATE.with(|cell| cell.borrow().warnings.len())
}

#[no_mangle]
pub extern "C" fn lambda_pdf_clear() {
    STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        st.result.clear();
        st.result.shrink_to_fit();
        st.error.clear();
        st.error.shrink_to_fit();
        st.warnings.clear();
        st.warnings.shrink_to_fit();
    });
}

fn set_error(msg: &str) {
    STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        st.result.clear();
        st.warnings.clear();
        st.error = msg.as_bytes().to_vec();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(json: &str) -> (i32, String) {
        let status = unsafe { lambda_pdf_render(json.as_ptr(), json.len()) };
        let len = lambda_pdf_warnings_len();
        let warnings = if len == 0 {
            String::new()
        } else {
            let bytes = unsafe { std::slice::from_raw_parts(lambda_pdf_warnings_ptr(), len) };
            String::from_utf8(bytes.to_vec()).unwrap()
        };
        (status, warnings)
    }

    #[test]
    fn warnings_do_not_leak_between_renders() {
        let missing = "{\"html\":\"<p>\u{2713}</p>\"}";
        let (status, warnings) = render(missing);
        assert_eq!(status, 0);
        assert!(warnings.starts_with("[{\"code\":\"missing_glyph\",\"message\":\""));

        // No `clear` in between: the next render alone must replace the buffer.
        assert_eq!(render("{\"html\":\"<p>ok</p>\"}"), (0, String::new()));

        render(missing);
        assert_eq!(render("not json"), (1, String::new()));

        render(missing);
        lambda_pdf_clear();
        assert_eq!(lambda_pdf_warnings_len(), 0);
    }
}

use std::cell::RefCell;

use crate::render_pdf_from_json;

const MAX_REQUEST_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
struct FfiState {
    result: Vec<u8>,
    error: Vec<u8>,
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

    match render_pdf_from_json(json_str) {
        Ok(bytes) => {
            STATE.with(|cell| {
                let mut st = cell.borrow_mut();
                st.error.clear();
                st.result = bytes;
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

#[no_mangle]
pub extern "C" fn lambda_pdf_clear() {
    STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        st.result.clear();
        st.result.shrink_to_fit();
        st.error.clear();
        st.error.shrink_to_fit();
    });
}

fn set_error(msg: &str) {
    STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        st.result.clear();
        st.error = msg.as_bytes().to_vec();
    });
}

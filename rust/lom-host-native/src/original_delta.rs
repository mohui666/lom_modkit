use std::{panic::catch_unwind, slice};

/// # Safety
/// The request and output length pointers must address valid caller-owned buffers.
#[no_mangle]
pub unsafe extern "C" fn lom_original_delta_v1(
    request: *const u8,
    length: i32,
    output_length: *mut i32,
) -> *mut u8 {
    if request.is_null() || output_length.is_null() || !(1..=64 * 1024 * 1024).contains(&length) {
        return std::ptr::null_mut();
    }
    let result = catch_unwind(|| {
        let bytes = unsafe { slice::from_raw_parts(request, length as usize) };
        let result = serde_json::from_slice(bytes)
            .map_err(lom_core::Error::from)
            .and_then(|request| lom_core::package::materialize_vanilla_deltas(&request));
        match result {
            Ok(data) => data,
            Err(error) => serde_json::json!({"error": format!("{error:#}")}),
        }
    });
    let Ok(result) = result else {
        return std::ptr::null_mut();
    };
    let Ok(bytes) = serde_json::to_vec(&result) else {
        return std::ptr::null_mut();
    };
    let Ok(length) = i32::try_from(bytes.len()) else {
        return std::ptr::null_mut();
    };
    unsafe { *output_length = length };
    Box::into_raw(bytes.into_boxed_slice()).cast::<u8>()
}

/// # Safety
/// The pointer and length must come from one successful call and be freed once.
#[no_mangle]
pub unsafe extern "C" fn lom_original_delta_free_v1(bytes: *mut u8, length: i32) {
    if !bytes.is_null() && length > 0 {
        let pointer = std::ptr::slice_from_raw_parts_mut(bytes, length as usize);
        drop(unsafe { Box::from_raw(pointer) });
    }
}

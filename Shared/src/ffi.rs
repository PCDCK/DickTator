//! macOS bridge. Swift holds the model owner for the lifetime of each
//! recognition session and confines every call to the recognition queue.
use crate::{Decoder, Models};
use std::{
    ffi::{CStr, CString, c_char},
    ptr, slice,
};

pub struct Live {
    decoder: Option<Decoder<'static>>,
    output: CString,
}

// SAFETY: Swift passes only NUL-terminated UTF-8 strings for the duration of
// this call. Digest pinning uses the same build-time manifest as Windows.
#[unsafe(no_mangle)]
unsafe extern "C" fn dictation_matches_model(name: *const c_char, sha256: *const c_char) -> bool {
    if name.is_null() || sha256.is_null() {
        return false;
    }
    let name = unsafe { CStr::from_ptr(name) }.to_bytes();
    let sha256 = unsafe { CStr::from_ptr(sha256) }.to_bytes();
    sha256.len() == 64
        && include_str!("../../Resources/Models.lock")
            .lines()
            .skip(1)
            .any(|row| {
                let mut fields = row.split_ascii_whitespace();
                fields.next().map(str::as_bytes) == Some(name)
                    && fields.nth(1).map(str::as_bytes) == Some(sha256)
            })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dictation_new(
    model: *const Models,
    language: *const c_char,
    prime: bool,
) -> *mut Live {
    // SAFETY: tinyasr_load_file and this function are linked into a single
    // static library. RecognitionSession retains the model until after free.
    let Some(model) = (unsafe { model.as_ref() }) else {
        return ptr::null_mut();
    };
    if language.is_null() {
        return ptr::null_mut();
    }
    let Ok(lang) = (unsafe { CStr::from_ptr(language) }).to_str() else {
        return ptr::null_mut();
    };
    let Ok(decoder) = Decoder::with_priming(model, lang, prime) else {
        return ptr::null_mut();
    };
    Box::into_raw(Box::new(Live {
        decoder: Some(decoder),
        output: CString::default(),
    }))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dictation_push(
    live: *mut Live,
    pcm: *const f32,
    count: usize,
    preview: *mut *const c_char,
) -> bool {
    // SAFETY: live is unique on the queue, preview points to a writable slot
    // and the audio buffer belongs to Swift for the duration of this call.
    let Some(out) = (unsafe { preview.as_mut() }) else {
        return false;
    };
    *out = ptr::null();
    let Some(live) = (unsafe { live.as_mut() }) else {
        return false;
    };
    let Some(decoder) = live.decoder.as_mut() else {
        return false;
    };
    if count == 0 {
        return true;
    }
    if pcm.is_null() || count > isize::MAX as usize / size_of::<f32>() {
        return false;
    }
    let samples = unsafe { slice::from_raw_parts(pcm, count) };
    if let Some(draft) = decoder.push(samples) {
        let Ok(text) = CString::new(draft) else {
            return false;
        };
        live.output = text;
        *out = live.output.as_ptr();
    }
    true
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dictation_finish(live: *mut Live) -> *const c_char {
    // SAFETY: each live handle is used by one queue. Taking the decoder
    // prevents a second finish or a push after the final event.
    let Some(live) = (unsafe { live.as_mut() }) else {
        return ptr::null();
    };
    let Some(decoder) = live.decoder.take() else {
        return ptr::null();
    };
    let Ok(text) = CString::new(decoder.finish()) else {
        return ptr::null();
    };
    live.output = text;
    live.output.as_ptr()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dictation_free(live: *mut Live) {
    if !live.is_null() {
        // SAFETY: ownership is transferred exactly once by RecognitionSession.
        drop(unsafe { Box::from_raw(live) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_uncompressed_pinned_models_are_accepted() {
        for row in include_str!("../../Resources/Models.lock").lines().skip(1) {
            let mut fields = row.split_whitespace().map(|s| CString::new(s).unwrap());
            let name = fields.next().unwrap();
            let archive = fields.next().unwrap();
            let digest = fields.next().unwrap();
            unsafe {
                assert!(dictation_matches_model(name.as_ptr(), digest.as_ptr()));
                assert!(!dictation_matches_model(name.as_ptr(), archive.as_ptr()));
                assert!(!dictation_matches_model(
                    c"unknown".as_ptr(),
                    digest.as_ptr()
                ));
            }
        }
    }

    #[test]
    fn missing_session_is_rejected() {
        unsafe {
            let mut draft = c"old".as_ptr();
            assert!(!dictation_push(ptr::null_mut(), ptr::null(), 0, &mut draft));
            assert!(draft.is_null());
            assert!(dictation_finish(ptr::null_mut()).is_null());
            dictation_free(ptr::null_mut());
        }
    }
}

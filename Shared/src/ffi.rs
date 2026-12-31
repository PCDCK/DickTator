//! macOS bridge. Swift holds the model owner for the lifetime of each
//! recognition session and confines every call to the recognition queue.
use crate::{Decoder, Models, studio::SpeechModel};
use std::{
    ffi::{CStr, CString, c_char},
    ptr, slice,
    sync::Arc,
};

pub struct Live {
    decoder: Option<Decoder<'static>>,
    output: CString,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dictation_model_load(directory: *const c_char, threads: u32) -> *const Models {
    if directory.is_null() {
        return ptr::null();
    }
    // SAFETY: Swift passes a NUL-terminated path for the duration of the call.
    let Ok(path) = (unsafe { CStr::from_ptr(directory) }).to_str() else {
        return ptr::null();
    };
    SpeechModel::Files(path.into())
        .load_with_threads(threads.clamp(1, 64) as usize)
        .map_or(ptr::null(), Arc::into_raw)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dictation_model_free(model: *const Models) {
    if !model.is_null() {
        // SAFETY: each successful dictation_model_load transfers a strong
        // reference, released once by TinyASREngine after its last session.
        drop(unsafe { Arc::from_raw(model) });
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dictation_new(
    model: *const Models,
    language: *const c_char,
    prime: bool,
) -> *mut Live {
    // SAFETY: RecognitionSession retains the model until after dictation_free.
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
    fn null_model_inputs_are_rejected() {
        unsafe {
            assert!(dictation_model_load(ptr::null(), 4).is_null());
            assert!(dictation_new(ptr::null(), c"ru".as_ptr(), true).is_null());
            dictation_model_free(ptr::null());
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

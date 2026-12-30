pub use dicktator_core::{Decoder, LANGUAGES, suffix};
use dicktator_core::{
    Files, Models,
    studio::{Assets, SpeechModel},
};
use std::path::PathBuf;

const ASR: &[u8] = include_bytes!("../../.build/Models/en-ru-uk.tzf");
const VAD: &[u8] = include_bytes!("../../.build/Models/silero_vad.onnx");

pub fn assets() -> Result<Assets, &'static str> {
    let executable = std::env::current_exe().map_err(|_| "Не удалось определить путь программы")?;
    let root = executable
        .parent()
        .ok_or("Не удалось найти папку программы")?;
    Ok(Assets {
        speech: SpeechModel::Embedded { asr: ASR, vad: VAD },
        translations: PathBuf::from(root).join("Translations"),
    })
}

pub fn load() -> Result<Models, &'static str> {
    let mut models = Models::load(Files { asr: ASR, vad: VAD })?;
    models.set_threads(std::thread::available_parallelism().map_or(1, |n| n.get().min(4)));
    Ok(models)
}

pub fn self_test() -> Result<(), String> {
    let models = load()?;
    for language in LANGUAGES {
        let mut decoder = Decoder::new(&models, language)?;
        for _ in 0..20 {
            decoder.push(&[0.0; 800]);
        }
        if !decoder.finish().is_empty() {
            return Err(format!("Unexpected transcript for silence ({language})"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_models_accept_both_languages_and_ignore_silence() {
        self_test().unwrap();
    }

    #[test]
    #[ignore = "provide synthetic 16 kHz mono signed 16-bit little-endian ru.pcm and en.pcm"]
    fn synthetic_speech() {
        let models = load().unwrap();
        let dir = std::path::PathBuf::from(std::env::var_os("DICKTATOR_TEST_AUDIO").unwrap());
        for (lang, expected) in [("ru", "привет"), ("en", "hello")] {
            let pcm = std::fs::read(dir.join(format!("{lang}.pcm"))).unwrap();
            let mut decoder = Decoder::new(&models, lang).unwrap();
            let mut preview = false;
            for bytes in pcm.chunks(1600) {
                let samples: Vec<_> = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|v| i16::from_le_bytes(*v) as f32 / 32768.0)
                    .collect();
                preview |= decoder.push(&samples).is_some_and(|t| !t.is_empty());
            }
            let text = decoder.finish();
            assert!(preview, "{lang} preview");
            assert!(
                text.to_lowercase().contains(expected),
                "unexpected {lang} transcript: {text}"
            );
        }
    }
}

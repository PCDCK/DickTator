//! Verified TinyASR weights shared by dictation, live capture and import.
use super::{MODEL, Result};
use crate::{
    Files, Models,
    weights::{Weights, verified_file},
};
use sha2::{Digest, Sha256};
use std::{path::PathBuf, sync::Arc, thread};

const ASR: &str = "en-ru-uk.tzf";
const VAD: &str = "silero_vad.onnx";
static SPEECH: Weights<Models> = Weights::new();

pub enum SpeechModel {
    Embedded {
        asr: &'static [u8],
        vad: &'static [u8],
    },
    Files(PathBuf),
}

fn pinned(name: &str) -> Result<&'static str> {
    include_str!("../../../Resources/Models.lock")
        .lines()
        .skip(1)
        .find_map(|row| {
            let mut fields = row.split_ascii_whitespace();
            if fields.next() == Some(name) {
                fields.nth(1)
            } else {
                None
            }
        })
        .ok_or(MODEL)
}

impl SpeechModel {
    fn threads() -> usize {
        thread::available_parallelism().map_or(1, |n| n.get().min(4))
    }

    pub fn load(self) -> Result<Arc<Models>> {
        self.load_with_threads(Self::threads())
    }

    pub(crate) fn load_with_threads(self, threads: usize) -> Result<Arc<Models>> {
        // Verify the precise bytes that will be decoded, including on a warm
        // request. Never reopen a user-replaceable path after verification.
        let (speech, voice);
        let shared = threads == Self::threads();
        let current = if shared { SPEECH.current() } else { None };
        let files = match self {
            Self::Embedded { asr, vad } => {
                for (name, data) in [(ASR, asr), (VAD, vad)] {
                    if pinned(name)? != format!("{:x}", Sha256::digest(data)) {
                        return Err(MODEL);
                    }
                }
                Files { asr, vad }
            }
            Self::Files(root) => {
                let read = |name: &str| {
                    verified_file(
                        &root.join(name),
                        pinned(name)?,
                        current.is_none(),
                        MODEL,
                        MODEL,
                    )
                };
                speech = read(ASR)?;
                voice = read(VAD)?;
                Files {
                    asr: &speech,
                    vad: &voice,
                }
            }
        };
        if let Some(ready) = current {
            return Ok(ready);
        }
        let build = || {
            let mut models = Models::load(files).map_err(|_| MODEL)?;
            models.set_threads(threads);
            Ok(models)
        };
        if shared {
            SPEECH.get(build)
        } else {
            // Benchmarks may request a different thread count. Never change
            // an executor that another session is already using.
            build().map(Arc::new)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_uncompressed_pinned_models_are_accepted() {
        for row in include_str!("../../../Resources/Models.lock")
            .lines()
            .skip(1)
        {
            let mut fields = row.split_ascii_whitespace();
            let name = fields.next().unwrap();
            let archive = fields.next().unwrap();
            let digest = fields.next().unwrap();
            assert_eq!(pinned(name), Ok(digest));
            assert_ne!(pinned(name), Ok(archive));
            assert!(pinned("unknown").is_err());
        }
    }

    #[test]
    #[ignore = "requires the verified speech models"]
    fn shared_model_does_not_mask_missing_or_changed_resources() {
        let load = || {
            SpeechModel::Files("../.build/Models".into())
                .load()
                .unwrap()
        };
        let first = load();
        let second = load();
        assert!(Arc::ptr_eq(&first, &second));
        assert!(SpeechModel::Files("no-models".into()).load().is_err());
        assert!(
            SpeechModel::Embedded {
                asr: b"bad",
                vad: b"bad"
            }
            .load()
            .is_err()
        );
    }
}

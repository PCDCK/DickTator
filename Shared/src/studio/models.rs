//! Verified TinyASR weights shared by dictation, live capture and import.
use super::{MODEL, Result};
use crate::{Files, Models, weights::Weights};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
};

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

fn pinned(name: &str, digest: &str) -> bool {
    include_str!("../../../Resources/Models.lock")
        .lines()
        .skip(1)
        .any(|row| {
            let mut fields = row.split_ascii_whitespace();
            fields.next() == Some(name) && fields.nth(1) == Some(digest)
        })
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let file = File::open(path).map_err(|_| MODEL)?;
    let limit = 48 * 1024 * 1024;
    let size = file.metadata().map_err(|_| MODEL)?.len();
    if size == 0 || size > limit {
        return Err(MODEL);
    }
    let mut data = Vec::with_capacity(size as usize);
    file.take(size).read_to_end(&mut data).map_err(|_| MODEL)?;
    Ok(data)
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
        let files = match self {
            Self::Embedded { asr, vad } => Files { asr, vad },
            Self::Files(root) => {
                speech = read(&root.join(ASR))?;
                voice = read(&root.join(VAD))?;
                Files {
                    asr: &speech,
                    vad: &voice,
                }
            }
        };
        for (name, data) in [(ASR, files.asr), (VAD, files.vad)] {
            if !pinned(name, &format!("{:x}", Sha256::digest(data))) {
                return Err(MODEL);
            }
        }
        let build = || {
            let mut models = Models::load(files).map_err(|_| MODEL)?;
            models.set_threads(threads);
            Ok(models)
        };
        if threads == Self::threads() {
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
            assert!(pinned(name, digest));
            assert!(!pinned(name, archive));
            assert!(!pinned("unknown", digest));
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

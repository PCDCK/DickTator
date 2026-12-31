use super::{LanguageModel, Result, SpeechChunk, StreamingDetector};
use crate::{Decoder, LANGUAGES, Models, studio::MODEL, suffix};
use std::sync::Arc;

/// Both desktop clients use this selection. Explicit language sessions
/// go straight to their existing decoder without loading a detector.
pub enum Dictation<'a> {
    Manual(Decoder<'a>),
    Auto(AutoDecoder<'a>),
}

impl Dictation<'_> {
    pub fn active_language(&self) -> Option<&'static str> {
        match self {
            Self::Manual(decoder) => LANGUAGES.into_iter().find(|&s| s == decoder.session.lang()),
            Self::Auto(decoder) => decoder.active_language(),
        }
    }

    pub fn try_push(&mut self, pcm: &[f32]) -> Result<Option<String>> {
        match self {
            Self::Manual(decoder) => Ok(decoder.push(pcm)),
            Self::Auto(decoder) => decoder.try_push(pcm),
        }
    }

    pub fn try_finish(self) -> Result<(String, Option<&'static str>)> {
        match self {
            Self::Auto(decoder) => decoder.try_finish(),
            Self::Manual(decoder) => {
                let language = LANGUAGES.into_iter().find(|&s| s == decoder.session.lang());
                Ok((decoder.finish(), language))
            }
        }
    }
}

/// Automatic dictation uses the same decoder as an explicit language. Only
/// completed language runs are joined here. Partial words stay replaceable.
pub struct AutoDecoder<'a> {
    // Keep manual sessions small when both modes share one opaque handle.
    detector: Box<StreamingDetector<'a>>,
    text: Segments<'a>,
}

impl<'a> AutoDecoder<'a> {
    pub fn new(models: &'a Models, lid: Arc<LanguageModel>, fallback: &str) -> Result<Self> {
        Self::with_priming(models, lid, fallback, true)
    }

    pub(crate) fn with_priming(
        models: &'a Models,
        lid: Arc<LanguageModel>,
        fallback: &str,
        prime: bool,
    ) -> Result<Self> {
        Ok(Self {
            detector: Box::new(StreamingDetector::new(models, lid, fallback)?),
            text: Segments {
                models,
                prime,
                decoder: None,
                committed: String::new(),
            },
        })
    }

    pub fn active_language(&self) -> Option<&'static str> {
        self.detector.active_language()
    }

    pub fn push(&mut self, pcm: &[f32]) -> Option<String> {
        // new() has checked both possible recognition languages. push takes
        // &mut self, and finish consumes self, so this stream is always open.
        self.try_push(pcm).expect("validated dictation languages")
    }

    pub fn try_push(&mut self, pcm: &[f32]) -> Result<Option<String>> {
        let mut preview = None;
        self.detector.push(pcm, |chunk| {
            if let Some(draft) = self.text.push(chunk)? {
                preview = Some(draft);
            }
            Ok(())
        })?;
        Ok(preview)
    }

    pub fn finish(self) -> String {
        self.try_finish().expect("validated dictation languages").0
    }

    /// The final, short utterance may decide the language only at stop.
    pub fn try_finish(mut self) -> Result<(String, Option<&'static str>)> {
        self.detector
            .finish(|chunk| self.text.push(chunk).map(drop))?;
        self.text.commit();
        Ok((self.text.committed, self.detector.active_language()))
    }
}

struct Segments<'a> {
    models: &'a Models,
    prime: bool,
    decoder: Option<Decoder<'a>>,
    committed: String,
}

impl Segments<'_> {
    fn commit(&mut self) {
        if let Some(decoder) = self.decoder.take() {
            join(&mut self.committed, &decoder.finish());
        }
    }

    fn push(&mut self, chunk: SpeechChunk<'_>) -> Result<Option<String>> {
        let changed = self
            .decoder
            .as_ref()
            .is_some_and(|d| d.session.lang() != chunk.language);
        if changed {
            self.commit();
        }
        let decoder = match self.decoder.as_mut() {
            Some(decoder) => decoder,
            None => self.decoder.insert(
                Decoder::with_priming(self.models, chunk.language, self.prime)
                    .map_err(|_| MODEL)?,
            ),
        };
        let draft = decoder.push(chunk.pcm);
        if self.committed.is_empty() || (draft.is_none() && !changed) {
            return Ok(draft);
        }
        let mut text = suffix(&self.committed, 300).to_owned();
        if let Some(draft) = draft {
            join(&mut text, &draft);
        }
        Ok(Some(suffix(&text, 300).to_owned()))
    }
}

fn join(prefix: &mut String, text: &str) {
    if !prefix.is_empty() && !text.is_empty() {
        prefix.push(' ');
    }
    prefix.push_str(text);
}

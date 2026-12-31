//! A separate detector for each automatic source. Both the streaming decoder
//! and the file decoder see each sample exactly once. A language boundary
//! closes just that segment. Recording, seeking and the other lanes continue.
use super::super::{AUTO, SpokenLanguage};
use super::{Config, Control, Models, Phrases, Result, Translator};
use crate::language::{LanguageModel, SpeechChunk, StreamingDetector};
use std::{cell::OnceCell, path::Path, sync::Arc};

/// One slot per direction, shared by all the tracks in the speech worker.
/// Initial silence, or a recording in one language, never loads the other model.
pub(super) struct Direction<'a> {
    directory: &'a Path,
    language: &'static str,
    translator: OnceCell<Result<Translator>>,
}

impl<'a> Direction<'a> {
    pub(super) fn new(directory: &'a Path, language: &'static str) -> Self {
        Self {
            directory,
            language,
            translator: OnceCell::new(),
        }
    }

    pub(super) fn model(&self) -> Result<&Translator> {
        self.translator
            .get_or_init(|| Translator::load(self.directory, self.language))
            .as_ref()
            .map_err(|e| *e)
    }
}

pub(super) trait Recognize<'a>: Sized {
    fn begin(models: &'a Models, language: &'static str, cues: Phrases<'a>) -> Result<Self>;
    fn feed(&mut self, control: &Control, pcm: &[f32]) -> Result<()>;
    fn end(self, control: &Control) -> Result<()>;
}

pub(super) struct Stream<'a, R> {
    detector: Option<StreamingDetector<'a>>,
    shown: Option<&'static str>,
    part: Part<'a, R>,
}

struct Part<'a, R> {
    models: &'a Models,
    translations: &'a [Direction<'a>],
    index: usize,
    current: Option<(SpokenLanguage, R)>,
}

impl<'a, R: Recognize<'a>> Part<'a, R> {
    fn start(&mut self, language: SpokenLanguage, offset: Option<u64>) -> Result<()> {
        let translator = self
            .translations
            .iter()
            .find(|t| t.language == language.code());
        if offset.is_none()
            && let Some(direction) = translator
        {
            // Keep the early model checks for explicitly configured sources.
            direction.model()?;
        }
        let mut cues = Phrases::new(self.index, translator);
        if let Some(start) = offset {
            cues.language = Some(language);
            cues.alternate = self
                .translations
                .iter()
                .find(|t| t.language != language.code());
            cues.offset_ms = super::ms(start);
        }
        self.current = Some((language, R::begin(self.models, language.code(), cues)?));
        Ok(())
    }

    fn feed(&mut self, control: &Control, piece: SpeechChunk<'_>) -> Result<()> {
        let language = SpokenLanguage::from_code(piece.language)?;
        if !self.current.as_ref().is_some_and(|s| s.0 == language) {
            self.end(control)?;
            self.start(language, Some(piece.start_sample))?;
        }
        self.send(control, piece.pcm)
    }

    fn send(&mut self, control: &Control, pcm: &[f32]) -> Result<()> {
        let (_, decoder) = self.current.as_mut().ok_or(super::INFERENCE)?;
        decoder.feed(control, pcm)
    }

    fn end(&mut self, control: &Control) -> Result<()> {
        if let Some((_, decoder)) = self.current.take() {
            decoder.end(control)?;
        }
        Ok(())
    }
}

impl<'a, R: Recognize<'a>> Stream<'a, R> {
    pub(super) fn new(
        config: &Config,
        index: usize,
        models: &'a Models,
        translations: &'a [Direction<'a>],
        detector_model: Option<&Arc<LanguageModel>>,
    ) -> Result<Self> {
        let language = &config.tracks[index].language;
        let mut part = Part {
            models,
            translations,
            index,
            current: None,
        };
        let detector = if language == AUTO {
            let fallback = config.fallback_language.unwrap_or(SpokenLanguage::Russian);
            let lid = detector_model.ok_or(super::INFERENCE)?;
            Some(StreamingDetector::new(
                models,
                Arc::clone(lid),
                fallback.code(),
            )?)
        } else {
            part.start(SpokenLanguage::from_code(language)?, None)?;
            None
        };
        Ok(Self {
            detector,
            shown: None,
            part,
        })
    }

    fn show(&mut self, control: &Control) -> Result<()> {
        let active = self
            .detector
            .as_ref()
            .and_then(StreamingDetector::active_language);
        if active != self.shown {
            self.shown = active;
            let language = active.map(SpokenLanguage::from_code).transpose()?;
            control.lock().view.meters[self.part.index].language = language;
        }
        Ok(())
    }

    pub(super) fn push(&mut self, control: &Control, pcm: &[f32]) -> Result<()> {
        if let Some(detector) = &mut self.detector {
            detector.push(pcm, |piece| self.part.feed(control, piece))?;
            self.show(control)
        } else {
            self.part.send(control, pcm)
        }
    }

    pub(super) fn finish(mut self, control: &Control) -> Result<()> {
        if let Some(detector) = &mut self.detector {
            detector.finish(|piece| self.part.feed(control, piece))?;
            self.show(control)?;
        }
        self.part.end(control)
    }
}

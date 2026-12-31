use super::{Assets, Config, Control, Cue, Mode, Result, audio, export, record};
use crate::{Decoder, PRIME_MS, PRIMING, SAMPLE_RATE, append, suffix, translation::Translator};
use std::{
    collections::BTreeMap,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tinyasr::{DEFAULT_BEAM, Event, Models, Transcription, Word};

const INFERENCE: &str = "Не удалось начать распознавание";

struct Lane<'a> {
    decoder: Decoder<'a>,
    cues: Phrases<'a>,
    last_draft: Option<Instant>,
    needs_preview: bool,
}

/// File and live decoders publish the same timed, searchable phrases.
struct Phrases<'a> {
    index: usize,
    translator: Option<&'a Translator>,
    last_word: Option<Word>,
    last_end: u64,
}

fn time(seconds: f32) -> u64 {
    // Remove the priming silence shared with dictation.
    ((seconds * 1000.).round() as u64).saturating_sub(PRIME_MS)
}

impl<'a> Phrases<'a> {
    fn new(index: usize, translator: Option<&'a Translator>) -> Self {
        Self {
            index,
            translator,
            last_word: None,
            last_end: 0,
        }
    }

    fn commit(&mut self, control: &Control, words: &[Word], limit_ms: u64) {
        let skip =
            usize::from(self.last_word.is_some() && self.last_word.as_ref() == words.first());
        if let Some(w) = words.last() {
            self.last_word = Some(w.clone());
        }
        let words = &words[skip..];
        let mut start = 0;
        for i in 0..words.len() {
            let last = &words[i];
            let split = i + 1 == words.len()
                || (!words[i + 1].join
                    && (last.end - words[start].start >= 6.
                        || i - start >= 13
                        || last.text.ends_with(['.', '?', '!'])));
            if !split {
                continue;
            }
            let mut original = String::new();
            append(&mut original, &words[start..=i]);
            if !original.is_empty() {
                let (begin, end) = interval(&words[start], last, self.last_end, limit_ms);
                self.last_end = end;
                let translated = self
                    .translator
                    .map_or_else(String::new, |engine| engine.translate(&original));
                let cue = Cue {
                    track: self.index,
                    start: begin,
                    end,
                    original,
                    translated,
                };
                control.lock().commit(cue);
            }
            start = i + 1;
        }
    }
}

// TinyASR pads a partial final frame with zeros. Never export the padding.
fn interval(first: &Word, last: &Word, previous: u64, limit: u64) -> (u64, u64) {
    let begin = time(first.start).max(previous).min(limit.saturating_sub(1));
    (begin, time(last.end).max(begin + 1).min(limit))
}

impl Lane<'_> {
    fn reset_draft(&mut self, control: &Control) {
        self.last_draft = None;
        self.needs_preview = false;
        let mut state = control.lock();
        let meter = &mut state.view.meters[self.cues.index];
        meter.draft.clear();
        meter.translated.clear();
    }

    fn update(&mut self, control: &Control, events: Vec<Event>) {
        for event in events {
            match event {
                Event::Eou { .. } => {}
                Event::Commit(words) => {
                    self.cues.commit(control, &words, u64::MAX);
                    self.reset_draft(control);
                }
                Event::Replace(words) => {
                    // A formatter may replace all words of this lane in one pass.
                    {
                        let mut state = control.lock();
                        state.cues.retain(|cue| cue.track != self.cues.index);
                        state.view.count = state.cues.len();
                        state.view.recent.retain(|cue| cue.track != self.cues.index);
                    }
                    self.cues.last_end = 0;
                    self.cues.last_word = None;
                    self.cues.commit(control, &words, u64::MAX);
                    self.reset_draft(control);
                }
                Event::Partial { open, tail } => {
                    let mut draft = String::new();
                    append(&mut draft, &open);
                    append(&mut draft, &tail);
                    let next = suffix(&draft, 300).to_owned();
                    let mut state = control.lock();
                    let meter = &mut state.view.meters[self.cues.index];
                    if meter.draft != next {
                        // A correction can even flip a negation. Never show the
                        // previous translation underneath the new draft.
                        meter.translated.clear();
                        self.needs_preview = !next.is_empty() && self.cues.translator.is_some();
                        meter.draft = next;
                    }
                }
            }
        }
    }

    fn push(&mut self, control: &Control, pcm: &[f32]) {
        for chunk in pcm.chunks(1600) {
            let events = self.decoder.session.push(chunk);
            self.update(control, events);
        }
        // Retry a deferred draft even when the next block is silence.
        if self.needs_preview
            && self
                .last_draft
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(400))
            && let Some(engine) = self.cues.translator
        {
            self.needs_preview = false;
            self.last_draft = Some(Instant::now());
            let draft = control.lock().view.meters[self.cues.index].draft.clone();
            let preview = engine.translate(&draft);
            control.lock().view.meters[self.cues.index].translated = preview;
        }
    }
}

pub(super) fn run(
    config: &Config,
    assets: Assets,
    control: &Control,
    rx: mpsc::Receiver<record::Packet>,
    recovery: &mut super::recovery::Recovery,
) -> Result<()> {
    let (send, speech) = mpsc::sync_channel(1024);
    if !config.mode.streams() {
        return infer(config, assets, control, speech);
    }
    let folder = if config.mode == Mode::Record {
        Some(export::create_folder(
            config.output.as_deref().ok_or("Выбери папку")?,
        )?)
    } else {
        None
    };
    control.lock().view.folder.clone_from(&folder);
    // Start writing immediately. A cold translation model can take longer to
    // load than the raw audio queue holds, especially with several sources.
    thread::scope(|scope| {
        let count = config.tracks.len();
        let checkpoints = folder.as_deref().and_then(|dir| {
            let (tx, rx) = mpsc::sync_channel(1);
            thread::Builder::new()
                .name("studio-recovery".into())
                .spawn_scoped(scope, move || {
                    recovery.listen(dir, control, &config.tracks, rx)
                })
                .ok()
                .map(|_| tx)
        });
        let dir = folder.as_deref();
        let writer = scope.spawn(move || {
            let result = record::collect(control, count, dir, rx, send, checkpoints);
            control.stop();
            result
        });
        let inference = infer(config, assets, control, speech);
        control.stop();
        let saved = writer.join().map_err(|_| "Сбой записи звука")?;
        inference.and(saved)
    })
}

fn infer(
    config: &Config,
    assets: Assets,
    control: &Control,
    speech: mpsc::Receiver<record::Block>,
) -> Result<()> {
    let mut languages = BTreeMap::new();
    if config.translate || config.mode == Mode::Text {
        for track in &config.tracks {
            if !languages.contains_key(&track.language) {
                languages.insert(
                    track.language.clone(),
                    Translator::load(&assets.translations, &track.language)?,
                );
            }
        }
    }
    if config.mode == Mode::Text {
        control.lock().view.loading = false;
        let translator = languages.get(&config.tracks[0].language).ok_or(INFERENCE)?;
        return super::document::run(&config.text, translator, control);
    }

    if config.mode == Mode::File
        && let Some(path) = config.input.as_deref().filter(|p| super::is_subtitle(p))
    {
        return super::subtitles::run(path, languages.get(&config.tracks[0].language), control);
    }

    let models = assets.speech.load()?;
    if config.mode == Mode::File {
        return transcribe(
            config,
            control,
            &models,
            languages.get(&config.tracks[0].language),
        );
    }
    let mut lanes = vec![];
    for (index, track) in config.tracks.iter().enumerate() {
        let decoder = Decoder::new(&models, &track.language).map_err(|_| INFERENCE)?;
        lanes.push(Lane {
            decoder,
            cues: Phrases::new(index, languages.get(&track.language)),
            last_draft: None,
            needs_preview: false,
        });
    }
    control.lock().view.loading = false;
    for block in speech {
        lanes[block.track].push(control, &block.pcm);
    }
    for lane in &mut lanes {
        let events = lane.decoder.session.finish();
        lane.update(control, events);
    }
    Ok(())
}

// A finished recording has no use for repeated live previews. Drain decoded
// pieces as PCM arrives so the recognizer can discard its older audio window.
fn transcribe(
    config: &Config,
    control: &Control,
    models: &Models,
    translator: Option<&Translator>,
) -> Result<()> {
    let path = config.input.as_deref().ok_or("Выбери аудиофайл")?;
    let mut decoder = Transcription::new(models, &config.tracks[0].language, DEFAULT_BEAM)
        .map_err(|_| INFERENCE)?;
    decoder.push(PRIMING);
    let mut phrases = Phrases::new(0, translator);
    let mut count = 0_u64;
    control.lock().view.loading = false;
    let mut drain = |decoder: &mut Transcription<'_>, count: u64| {
        if control.stopped() {
            return Err(super::STOPPED);
        }
        for words in decoder {
            if control.stopped() {
                return Err(super::STOPPED);
            }
            phrases.commit(control, &words, count * 1000 / u64::from(SAMPLE_RATE));
        }
        Ok(())
    };
    // A pull during a short VAD lead-in can discard the unvoiced onset.
    // Give it context and use exactly the same boundaries for WAV, Opus,
    // AAC etc. Only the recognizer holds the PCM, never a second buffer.
    const WINDOW: usize = SAMPLE_RATE as usize * 8;
    let mut remaining = WINDOW;
    let index = audio::decode_file(path, config.audio_track, |mut pcm, frames, total| {
        if control.stopped() {
            return Err(super::STOPPED);
        }
        while !pcm.is_empty() {
            let (chunk, rest) = pcm.split_at(pcm.len().min(remaining));
            decoder.push(chunk);
            pcm = rest;
            count += chunk.len() as u64;
            remaining -= chunk.len();
            if remaining == 0 {
                drain(&mut decoder, count)?;
                remaining = WINDOW;
            }
        }
        let mut state = control.lock();
        state.view.duration_ms = count * 1000 / u64::from(SAMPLE_RATE);
        state.view.progress = total
            .filter(|&n| n > 0)
            .map(|n| (frames.saturating_mul(100) / n).min(99) as u8);
        Ok(())
    })?;
    decoder.finish();
    drain(&mut decoder, count)?;
    let _ = control.media.set(index);
    control.lock().view.progress = Some(100);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_cue_ignores_leading_and_trailing_padding() {
        let word = Word {
            text: "ok".into(),
            join: false,
            start: 0.19,
            end: 1.24,
        };
        assert_eq!(interval(&word, &word, 0, 1001), (0, 1001));
        assert_eq!(interval(&word, &word, 950, 1001), (950, 1001));
        assert_eq!(interval(&word, &word, 0, u64::MAX), (0, 1040));
    }
}

use super::{Assets, Config, Control, Cue, Mode, Result, audio, export, record};
use crate::{Decoder, append, suffix, translation::Translator};
use std::{
    collections::BTreeMap,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tinyasr::{Event, Word};

const INFERENCE: &str = "Не удалось начать распознавание";

struct Lane<'a> {
    index: usize,
    decoder: Decoder<'a>,
    translator: Option<&'a Translator>,
    last_word: Option<Word>,
    last_end: u64,
    last_draft: Option<Instant>,
}

fn time(seconds: f32) -> u64 {
    // Remove the priming silence shared with dictation.
    ((seconds * 1000.).round() as u64).saturating_sub(200)
}

impl Lane<'_> {
    fn commit(&mut self, control: &Control, words: &[Word]) {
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
                let begin = time(words[start].start).max(self.last_end);
                self.last_end = time(last.end).max(begin + 1);
                let translated = self
                    .translator
                    .map_or_else(String::new, |engine| engine.translate(&original));
                let cue = Cue {
                    track: self.index,
                    start: begin,
                    end: self.last_end,
                    original,
                    translated,
                };
                control.lock().commit(cue);
            }
            start = i + 1;
        }
    }

    fn update(&mut self, control: &Control, events: Vec<Event>, live: bool) {
        for event in events {
            match event {
                Event::Eou { .. } => {}
                Event::Commit(words) => {
                    let skip = usize::from(
                        self.last_word.is_some() && self.last_word.as_ref() == words.first(),
                    );
                    self.commit(control, &words[skip..]);
                    if let Some(w) = words.last() {
                        self.last_word = Some(w.clone());
                    }
                    self.last_draft = None;
                    let mut state = control.lock();
                    let meter = &mut state.view.meters[self.index];
                    meter.draft.clear();
                    meter.translated.clear();
                }
                Event::Replace(words) => {
                    // A formatter may replace all words of this lane in one pass.
                    {
                        let mut state = control.lock();
                        state.cues.retain(|cue| cue.track != self.index);
                        state.view.count = state.cues.len();
                        state.view.recent.retain(|cue| cue.track != self.index);
                    }
                    self.last_end = 0;
                    self.commit(control, &words);
                }
                Event::Partial { open, tail } => {
                    let mut draft = String::new();
                    append(&mut draft, &open);
                    append(&mut draft, &tail);
                    let next = suffix(&draft, 300).to_owned();
                    let changed = control.lock().view.meters[self.index].draft != next;
                    if !changed {
                        continue;
                    }
                    let preview = if live
                        && self
                            .last_draft
                            .is_none_or(|t| t.elapsed() >= Duration::from_millis(400))
                    {
                        self.last_draft = Some(Instant::now());
                        self.translator.map(|engine| engine.translate(&next))
                    } else {
                        None
                    };
                    let mut state = control.lock();
                    let meter = &mut state.view.meters[self.index];
                    meter.draft = next;
                    if meter.draft.is_empty() {
                        meter.translated.clear();
                    } else if let Some(value) = preview {
                        meter.translated = value;
                    }
                }
            }
        }
    }

    fn push(&mut self, control: &Control, pcm: &[f32], live: bool) {
        for chunk in pcm.chunks(1600) {
            let events = self.decoder.session.push(chunk);
            self.update(control, events, live);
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
    let mut lanes = vec![];
    for (index, track) in config.tracks.iter().enumerate() {
        let decoder = Decoder::new(&models, &track.language).map_err(|_| INFERENCE)?;
        lanes.push(Lane {
            index,
            decoder,
            translator: languages.get(&track.language),
            last_word: None,
            last_end: 0,
            last_draft: None,
        });
    }
    control.lock().view.loading = false;
    let outcome = if config.mode == Mode::File {
        let path = config.input.as_deref().ok_or("Выбери аудиофайл")?;
        let mut count = 0;
        audio::decode_file(path, config.audio_track, |pcm, frames, total| {
            if control.stopped() {
                return Err(super::STOPPED);
            }
            lanes[0].push(control, pcm, false);
            count += pcm.len() as u64;
            let mut state = control.lock();
            state.view.duration_ms = count / 16;
            state.view.progress = total
                .filter(|&n| n > 0)
                .map(|n| (frames.saturating_mul(100) / n).min(99) as u8);
            Ok(())
        })
        .map(|index| {
            let _ = control.media.set(index);
        })
    } else {
        for block in speech {
            lanes[block.track].push(control, &block.pcm, true);
        }
        Ok(())
    };
    if outcome == Err(super::STOPPED) {
        return outcome;
    }
    for lane in &mut lanes {
        let events = lane.decoder.session.finish();
        lane.update(control, events, false);
    }
    if config.mode == Mode::File && outcome.is_ok() {
        control.lock().view.progress = Some(100);
    }
    outcome
}

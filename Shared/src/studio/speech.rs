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
    lead_ms: u64,
    last_word: Option<Word>,
    last_end: u64,
}

impl<'a> Phrases<'a> {
    fn new(index: usize, translator: Option<&'a Translator>) -> Self {
        Self {
            index,
            translator,
            lead_ms: PRIME_MS,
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
        let mut words = &words[skip..];
        while !words.is_empty() {
            let end = words
                .windows(2)
                .position(|pair| {
                    !pair[1].join
                        && (sentence_end(&pair[0].text) || pair[1].start - pair[0].end >= 1.2)
                })
                .map_or(words.len(), |i| i + 1);
            let (sentence, rest) = words.split_at(end);
            words = rest;
            let mut cues = self.break_lines(sentence, limit_ms);
            if let Some(engine) = self.translator {
                let parts: Vec<_> = cues.iter().map(|c| c.original.as_str()).collect();
                if let Some(translations) = engine.sentence(&parts) {
                    for (cue, translated) in cues.iter_mut().zip(translations) {
                        cue.translated = translated;
                    }
                } else {
                    for cue in &mut cues {
                        cue.translated = engine.translate(&cue.original);
                    }
                }
            }
            let mut state = control.lock();
            for cue in cues {
                state.commit(cue);
            }
        }
    }

    fn break_lines(&mut self, mut words: &[Word], limit_ms: u64) -> Vec<Cue> {
        let mut cues = Vec::new();
        while !words.is_empty() {
            let (line, rest) = words.split_at(line_end(words));
            words = rest;
            let mut original = String::new();
            append(&mut original, line);
            if original.is_empty() {
                continue;
            }
            let (start, end) = interval(
                &line[0],
                &line[line.len() - 1],
                self.last_end,
                limit_ms,
                self.lead_ms,
            );
            self.last_end = end;
            cues.push(Cue {
                track: self.index,
                start,
                end,
                original,
                translated: String::new(),
            });
        }
        cues
    }
}

pub(super) fn sentence_end(value: &str) -> bool {
    value
        .trim_end_matches(['"', '»', '”', ')', ']'])
        .ends_with(['.', '?', '!', '…'])
}

// Prefer clauses and audible pauses. Balance a short final remainder
// instead of sending the last one or two words to a cue of their own.
fn line_end(words: &[Word]) -> usize {
    let mut limit = 0;
    let mut chars = 0;
    for (i, word) in words.iter().enumerate() {
        chars += word.text.chars().count() + usize::from(i > 0 && !word.join);
        if words.get(i + 1).is_some_and(|next| next.join) {
            continue;
        }
        if limit > 0 && (i >= 14 || word.end - words[0].start > 6. || chars > 84) {
            break;
        }
        limit = i + 1;
    }
    if limit == words.len() {
        return limit;
    }
    let target = if words.len() - limit < 4 {
        words.len().div_ceil(2).min(limit)
    } else {
        limit
    };
    (1..=limit)
        .filter(|&i| !words[i].join && i >= target.div_ceil(2))
        .max_by_key(|&i| {
            let clause = words[i - 1].text.ends_with([',', ';', ':', '—']);
            let pause = (words[i].start - words[i - 1].end).clamp(0., 0.5);
            i32::from(clause) * 6 + (pause * 12.) as i32
                - i.abs_diff(target) as i32
                - i32::from(words.len() - i < 3) * 8
        })
        .unwrap_or(limit)
}

// TinyASR pads a partial final frame with zeros. Never export the padding.
fn interval(first: &Word, last: &Word, previous: u64, limit: u64, lead_ms: u64) -> (u64, u64) {
    let time = |s: f32| ((s * 1000.).round() as u64).saturating_sub(lead_ms);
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

const FILE_WINDOW: usize = SAMPLE_RATE as usize * 8;

fn file_decoder<'a>(models: &'a Models, language: &str) -> Result<(Transcription<'a>, u64)> {
    let mut decoder = Transcription::new(models, language, DEFAULT_BEAM).map_err(|_| INFERENCE)?;
    // On the FLEURS development split a shorter pre-roll reduced Russian
    // word errors. Keep the full 200 ms for English and all live streams.
    let lead_ms = if language == "ru" { 80 } else { PRIME_MS };
    decoder.push(&PRIMING[..lead_ms as usize * SAMPLE_RATE as usize / 1000]);
    Ok((decoder, lead_ms))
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
    let (mut decoder, lead_ms) = file_decoder(models, &config.tracks[0].language)?;
    let mut phrases = Phrases::new(0, translator);
    phrases.lead_ms = lead_ms;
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
    let mut remaining = FILE_WINDOW;
    let (index, envelope) =
        audio::decode_file(path, config.audio_track, |mut pcm, frames, total| {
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
                    remaining = FILE_WINDOW;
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
    let row = envelope.finish(count * 1000 / u64::from(SAMPLE_RATE));
    let _ = control.waveform.set(std::sync::Arc::new(vec![row]));
    control.lock().view.progress = Some(100);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the verified speech models"]
    fn silence_noise_and_tones_do_not_create_subtitles() {
        let models = super::super::SpeechModel::Files("../.build/Models".into())
            .load()
            .unwrap();
        let rate = SAMPLE_RATE as usize;
        let mut seed = 7_u32;
        let samples = (0..rate * 10)
            .map(|i| {
                let t = i as f32 / rate as f32;
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                match i / rate {
                    2..=4 => ((seed >> 8) as f32 / 16_777_216. - 0.5) * 0.04,
                    6..=8 => (std::f32::consts::TAU * 520. * t).sin() * 0.012,
                    _ => 0.,
                }
            })
            .collect::<Vec<_>>();
        for language in ["ru", "en"] {
            let (mut file, _) = file_decoder(&models, language).unwrap();
            for chunk in samples.chunks(FILE_WINDOW) {
                file.push(chunk);
                if chunk.len() == FILE_WINDOW {
                    assert!(file.next().is_none());
                }
            }
            file.finish();
            assert!(file.next().is_none());
        }
    }

    #[test]
    fn captions_prefer_pauses_and_do_not_leave_orphan_words() {
        let words: Vec<Word> =
            "I will send you a message once our train finally arrives at the next station."
                .split_whitespace()
                .enumerate()
                .map(|(i, text)| {
                    let start = i as f32 * 0.25 + if i >= 6 { 0.5 } else { 0. };
                    Word {
                        text: text.into(),
                        start,
                        end: start + 0.25,
                        join: false,
                    }
                })
                .collect();
        let cues = Phrases::new(1, None).break_lines(&words, 6000);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].original, "I will send you a message");
        assert_eq!(
            cues[1].original,
            "once our train finally arrives at the next station."
        );
        assert!(cues[0].end < cues[1].start);
        assert!(cues.iter().all(|cue| cue.track == 1));
    }

    #[test]
    fn quoted_endings_and_joined_tokens_survive_line_breaks() {
        assert!(sentence_end("да!»"));
        let mut words: Vec<Word> = (0..29)
            .map(|i| Word {
                text: "слово".to_string(),
                start: i as f32 * 0.35,
                end: (i + 1) as f32 * 0.35,
                join: false,
            })
            .collect();
        words[14].join = true;
        words[14].text = "-то".into();
        let cues = Phrases::new(0, None).break_lines(&words, u64::MAX);
        assert!(cues.iter().any(|c| c.original.contains("слово-то")));
        assert!(cues.iter().all(|c| c.original.chars().count() <= 84));
        let mut original = String::new();
        append(&mut original, &words);
        assert_eq!(
            cues.iter()
                .map(|c| c.original.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            original
        );
    }

    #[test]
    fn file_cue_ignores_leading_and_trailing_padding() {
        let word = Word {
            text: "ok".into(),
            join: false,
            start: 0.19,
            end: 1.24,
        };
        assert_eq!(interval(&word, &word, 0, 1001, PRIME_MS), (0, 1001));
        assert_eq!(interval(&word, &word, 950, 1001, PRIME_MS), (950, 1001));
        assert_eq!(interval(&word, &word, 0, u64::MAX, PRIME_MS), (0, 1040));
        assert_eq!(interval(&word, &word, 0, u64::MAX, 80).1, 1160);
    }
}

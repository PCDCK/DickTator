use std::time::Instant;
use tinyasr::{Event, Files, Models, Options, Session, Word};

pub const LANGUAGES: [&str; 2] = ["ru", "en"];

pub fn load() -> Result<Models, &'static str> {
    let mut models = Models::load(Files {
        asr: include_bytes!("../../.build/Models/en-ru-uk.tzf"),
        vad: include_bytes!("../../.build/Models/silero_vad.onnx"),
    })?;
    models.set_threads(std::thread::available_parallelism().map_or(1, |n| n.get().min(4)));
    Ok(models)
}

pub struct Decoder<'a> {
    session: Session<'a>,
    transcript: Transcript,
}

impl<'a> Decoder<'a> {
    pub fn new(models: &'a Models, language: &str) -> Result<Self, String> {
        let start = Instant::now();
        let options = Options {
            clock: Some(Box::new(move || start.elapsed().as_secs_f64())),
            ..Default::default()
        };
        let mut session = Session::new(models, language, options)?;
        // The same 200 ms of leading silence as on the Mac. No pre-recording.
        session.push(&[0.0; 3200]);
        Ok(Self {
            session,
            transcript: Transcript::default(),
        })
    }

    pub fn push(&mut self, pcm: &[f32]) -> Option<String> {
        self.transcript.apply(self.session.push(pcm))
    }

    pub fn finish(mut self) -> String {
        self.transcript.apply(self.session.finish());
        self.transcript.committed
    }
}

#[derive(Default)]
struct Transcript {
    committed: String,
    last: Option<Word>,
}

// Never send terminal control characters, line breaks or tabs to an editor.
fn append(text: &mut String, words: &[Word]) {
    for word in words {
        let mut join = word.join;
        for part in word
            .text
            .split(|c: char| c.is_whitespace() || c.is_control())
            .filter(|s| !s.is_empty())
        {
            if !text.is_empty()
                && !join
                && !part.starts_with(['.', ',', '?', '!', ':', ';', '…', '%', ')', ']', '}', '»'])
                && !text.ends_with(['«', '(', '[', '{'])
            {
                text.push(' ');
            }
            text.push_str(part);
            join = false;
        }
    }
}

impl Transcript {
    fn apply(&mut self, events: Vec<Event>) -> Option<String> {
        let mut draft = None;
        for event in events {
            match event {
                Event::Replace(words) => {
                    *self = Self::default();
                    append(&mut self.committed, &words);
                    self.last = words.last().cloned();
                }
                Event::Commit(words) => {
                    // Only suppress an identical *timed* word on a segment boundary.
                    let skip =
                        usize::from(self.last.is_some() && self.last.as_ref() == words.first());
                    append(&mut self.committed, &words[skip..]);
                    if let Some(word) = words.last() {
                        self.last = Some(word.clone());
                    }
                }
                Event::Partial {
                    open,
                    tail: streaming,
                } => {
                    let mut tail = suffix(&self.committed, 300).to_owned();
                    append(&mut tail, &open);
                    append(&mut tail, &streaming);
                    draft = Some(suffix(&tail, 300).to_owned());
                    continue;
                }
                Event::Eou { .. } => continue,
            }
            draft = Some(suffix(&self.committed, 300).to_owned());
        }
        draft
    }
}

pub fn suffix(text: &str, limit: usize) -> &str {
    match text.char_indices().rev().nth(limit) {
        Some((i, c)) => &text[i + c.len_utf8()..],
        None => text,
    }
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

    fn word(text: &str, start: f32) -> Word {
        Word {
            text: text.into(),
            start,
            end: start + 0.2,
            join: false,
        }
    }

    #[test]
    fn preview_is_replaced_and_never_committed_implicitly() {
        let mut t = Transcript::default();
        let partial = |text| Event::Partial {
            open: vec![word("Раз", 0.0)],
            tail: vec![word(text, 0.5)],
        };
        assert_eq!(t.apply(vec![partial("два")]).unwrap(), "Раз два");
        assert_eq!(t.apply(vec![partial("три")]).unwrap(), "Раз три");
        assert!(t.committed.is_empty());
        t.apply(vec![Event::Commit(vec![word("Четыре", 0.5)])]);
        assert_eq!(t.committed, "Четыре");
        t.apply(vec![Event::Replace(vec![word("Пять.", 0.0)])]);
        assert_eq!(t.committed, "Пять.");
    }

    #[test]
    fn preserves_spoken_repetitions_not_duplicate_boundaries() {
        let mut t = Transcript::default();
        t.apply(vec![
            Event::Commit(vec![word("да", 0.)]),
            Event::Commit(vec![word("да", 0.), word("да", 0.3), word("!", 0.6)]),
            Event::Commit(vec![]),
        ]);
        assert_eq!(t.committed, "да да!");
    }

    #[test]
    fn single_line_input_with_punctuation_and_join() {
        let mut line = String::new();
        let mut joined = word("ся", 0.);
        joined.join = true;
        append(
            &mut line,
            &[
                word("\r\n«", 0.),
                word("Увидим", 0.),
                joined,
                word("»", 0.),
                word("!\u{1b}\n\tЗавтра\u{0}\u{2028}утром", 0.),
            ],
        );
        assert_eq!(line, "«Увидимся»! Завтра утром");
    }

    #[test]
    fn limits_only_the_preview_on_unicode_boundaries() {
        let mut t = Transcript::default();
        let long = "А🦀".repeat(400);
        let preview = t.apply(vec![Event::Commit(vec![word(&long, 0.)])]).unwrap();
        assert_eq!(preview, "А🦀".repeat(150));
        assert_eq!(t.committed, long);
    }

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

//! Translate ordinary text in bounded units. The display, clipboard and TXT
//! export concatenate the same segments, including the original whitespace.
use super::{Control, Cue, Result, STOPPED};
use crate::translation::Translator;

const LIMIT: usize = 768;

fn pieces(mut input: &str) -> impl Iterator<Item = &str> {
    let mut literals = crate::translation::literal_ranges(input).peekable();
    let mut offset = 0;
    std::iter::from_fn(move || {
        if input.is_empty() {
            return None;
        }
        let max = input.floor_char_boundary(LIMIT.min(input.len()));
        let window = &input[..max];
        let length = if let Some(line) = window.find('\n') {
            // Keep paragraph breaks together rather than building a cue for
            // each blank line of a pasted document.
            line + 1
                + window[line + 1..]
                    .bytes()
                    .take_while(|b| *b == b'\n')
                    .count()
        } else if max == input.len() || window.ends_with(char::is_whitespace) {
            max
        } else {
            let split = window.rsplit_once(char::is_whitespace);
            let end = split.map_or(max, |(_, tail)| max - tail.len());
            // A long unbroken URL or word still makes forward progress.
            window[..end]
                .match_indices(['.', '!', '?', '…'])
                .filter_map(|(i, mark)| {
                    let pos = i + mark.len();
                    window[pos..]
                        .starts_with(char::is_whitespace)
                        .then_some(pos)
                })
                .next_back()
                .unwrap_or(end)
        };
        // A URL or inline code may straddle the chunk boundary. Emit a
        // single long literal verbatim, never split it into model input.
        let mut cut = offset + length;
        while let Some(span) = literals.peek() {
            if span.start >= cut {
                break;
            }
            if span.end > cut {
                cut = if span.start > offset {
                    span.start
                } else {
                    span.end
                };
                break;
            }
            literals.next();
        }
        let (part, rest) = input.split_at(cut - offset);
        offset = cut;
        input = rest;
        Some(part)
    })
}

fn translate(piece: &str, translator: &Translator) -> String {
    let content = piece.trim();
    if content.is_empty() {
        return piece.to_owned();
    }
    let start = piece.len() - piece.trim_start().len();
    let mut out = piece[..start].to_owned();
    out.push_str(&translator.translate_document(content));
    out.push_str(&piece[start + content.len()..]);
    out
}

pub(super) fn translate_phrase(
    original: &str,
    translator: &Translator,
    check: impl Fn() -> Result<()>,
) -> Result<String> {
    let mut output = String::new();
    for piece in pieces(original) {
        check()?;
        output.push_str(&translate(piece, translator));
    }
    super::revision::line(&output)
}

pub(super) fn run(input: &str, translator: &Translator, control: &Control) -> Result<()> {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut consumed = 0;
    for piece in pieces(&normalized) {
        if control.stopped() {
            return Err(STOPPED);
        }
        let translated = translate(piece, translator);
        if control.stopped() {
            return Err(STOPPED);
        }
        consumed += piece.len();
        let mut state = control.lock();
        state.view.progress = Some((consumed * 100 / normalized.len()) as u8);
        state.commit(Cue {
            original: piece.to_owned(),
            translated,
            ..Default::default()
        });
    }
    Ok(())
}

pub(super) fn text(cues: &[Cue], translated: bool) -> String {
    cues.iter()
        .map(|c| {
            if translated {
                c.translated.as_str()
            } else {
                c.original.as_str()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_literal_is_not_split_or_sent_to_the_model() {
        let link = format!("https://example.org/{}", "любой".repeat(512));
        let text = format!("До {link} после.");
        assert_eq!(pieces(&text).collect::<Vec<_>>(), ["До ", &link, " после."]);
        let code = format!("{}{}", "a".repeat(LIMIT - 6), " \x60app --example\x60 end");
        let blocks = pieces(&code).collect::<Vec<_>>();
        assert_eq!(blocks.concat(), code);
        assert!(blocks.iter().any(|s| s.contains("\x60app --example\x60")));
    }

    #[test]
    fn preserves_paragraphs_and_limits_single_long_lines() {
        let sample = format!(
            "   Привет.\n\n \tHello!\n{} {} \n\n",
            "а".repeat(901),
            "🦀".repeat(1111)
        );
        let parts = pieces(&sample).collect::<Vec<_>>();
        assert_eq!(parts[0], "   Привет.\n\n");
        assert_eq!(parts.concat(), sample);
        assert!(
            parts
                .iter()
                .all(|part| !part.is_empty() && part.len() <= LIMIT)
        );
        assert_eq!(pieces("").count(), 0);
        assert_eq!(pieces(&"\n".repeat(LIMIT + 1)).count(), 2);
        let phrase = format!("A short sentence! More words {}", "there ".repeat(LIMIT));
        let parts = pieces(&phrase).collect::<Vec<_>>();
        assert_eq!(parts.concat(), phrase);
    }

    #[test]
    #[ignore = "requires the pinned translation files"]
    fn multi_paragraph_text_matches_the_clipboard_and_export() {
        use super::super::{Assets, Config, Mode, SpeechModel, Studio, Track};
        use std::{
            fs, thread,
            time::{Duration, Instant},
        };
        let assets = Assets {
            speech: SpeechModel::Files("unused".into()),
            translations: std::env::var_os("DICKTATOR_TEST_TRANSLATIONS")
                .unwrap_or_else(|| "../Vendor/Models".into())
                .into(),
        };
        let text = "  Сегодня хорошая погода.\r\n\r\n\tСегодня хорошая погода.  \r\n";
        let job = Studio::start(
            Config {
                mode: Mode::Text,
                tracks: vec![Track {
                    name: "Текст".into(),
                    language: "ru".into(),
                }],
                translate: true,
                input: None,
                audio_track: None,
                initial_gain: vec![],
                output: None,
                text: text.into(),
            },
            assets,
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while !job.snapshot().done {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(20));
        }
        let state = job.snapshot();
        assert!(state.error.is_empty(), "{}", state.error);
        assert_eq!(state.progress, Some(100));
        assert_eq!(job.text(false), text.replace("\r\n", "\n"));
        let translation = job.text(true);
        assert_eq!(translation.to_lowercase().matches("weather").count(), 2);
        assert!(
            translation.starts_with("  ")
                && translation.contains("\n\n\t")
                && translation.ends_with("  \n")
        );
        let out = job.export(&std::env::temp_dir()).unwrap();
        assert_eq!(
            fs::read_to_string(out.join("transcript.txt")).unwrap(),
            job.text(false)
        );
        assert_eq!(
            fs::read_to_string(out.join("translation.txt")).unwrap(),
            translation
        );
        assert_eq!(fs::read_dir(&out).unwrap().count(), 2);
        fs::remove_dir_all(out).unwrap();
    }
}

//! QA-only. Copy to Shared/examples and run compare_events <pcm-dir> <speech-dir>.
//! Compare stdout byte-for-byte after both runs exit successfully. No words,
//! paths, wall-clock measurements or PCM are printed. Each line represents
//! ONE fresh Session, not two independently decoded views of the same input.
//!
//! Three lowercase SHA-256 columns: per-call events, final UTF-8 text and
//! final word times. Four groups, in order: ru, ru low_cpu, en, en low_cpu.
//! Each group follows the scenarios in group() below. A/B must use the same
//! 16 kHz mono s16le ru.pcm and en.pcm, each with at least 1.5 s of speech.
use dicktator_core::studio::SpeechModel;
use sha2::{Digest, Sha256};
use std::{cell::Cell, env, fs, path::Path, process::ExitCode, rc::Rc};
use tinyasr::{Event, Models, Options, SAMPLE_RATE, Session, Word};

const RATE: usize = SAMPLE_RATE as usize;
const FRAME: usize = RATE / 25; // Session processes frames of 40 ms.
const BLOCK: usize = RATE / 20;
const USAGE: &str = "Usage: compare_events <pcm-dir> <speech-dir>";
type Result<T> = std::result::Result<T, &'static str>;

fn count(hash: &mut Sha256, n: usize) {
    hash.update((n as u64).to_le_bytes());
}

fn times(hash: &mut Sha256, word: &Word) {
    hash.update(word.start.to_bits().to_le_bytes());
    hash.update(word.end.to_bits().to_le_bytes());
}

fn words(hash: &mut Sha256, list: &[Word]) {
    count(hash, list.len());
    for word in list {
        count(hash, word.text.len());
        hash.update(word.text.as_bytes());
        hash.update([u8::from(word.join)]);
        times(hash, word);
    }
}

#[derive(Default)]
struct Trace {
    events: Sha256,
    committed: Vec<Word>,
}

impl Trace {
    // Empty calls and event order are significant. Every variable-width
    // field is length-prefixed; timings and probabilities use their raw bits.
    fn record(&mut self, call: u8, samples: usize, events: Vec<Event>) {
        self.events.update([call]);
        count(&mut self.events, samples);
        count(&mut self.events, events.len());
        for event in events {
            match event {
                Event::Commit(w) => {
                    self.events.update([b'C']);
                    words(&mut self.events, &w);
                    // Mirror Shared's suppression of one identical timed word.
                    let skip = usize::from(!w.is_empty() && self.committed.last() == w.first());
                    self.committed.extend(w.into_iter().skip(skip));
                }
                Event::Replace(w) => {
                    self.events.update([b'R']);
                    words(&mut self.events, &w);
                    self.committed = w;
                }
                Event::Partial { open, tail } => {
                    self.events.update([b'P']);
                    words(&mut self.events, &open);
                    words(&mut self.events, &tail);
                }
                Event::Eou { at, p } => {
                    self.events.update([b'E']);
                    self.events.update(at.to_bits().to_le_bytes());
                    self.events.update(p.to_bits().to_le_bytes());
                }
            }
        }
    }

    fn hashes(self) -> String {
        // Same joining/whitespace rules as dictation, independently hashed
        // from the complete event payloads above.
        let mut text = String::new();
        let mut timing = Sha256::new();
        count(&mut timing, self.committed.len());
        for word in &self.committed {
            times(&mut timing, word);
            let mut join = word.join;
            for part in word
                .text
                .split(|c: char| c.is_whitespace() || c.is_control())
                .filter(|s| !s.is_empty())
            {
                if !text.is_empty()
                    && !join
                    && !part
                        .starts_with(['.', ',', '?', '!', ':', ';', '…', '%', ')', ']', '}', '»'])
                    && !text.ends_with(['«', '(', '[', '{'])
                {
                    text.push(' ');
                }
                text.push_str(part);
                join = false;
            }
        }
        format!(
            "{:x}\t{:x}\t{:x}",
            self.events.finalize(),
            Sha256::digest(text.as_bytes()),
            timing.finalize()
        )
    }
}

#[derive(Clone, Copy)]
enum Bias {
    None,
    Sources,
    Phrases,
}

impl Bias {
    fn apply(self, session: &mut Session<'_>, enable: bool) {
        // Deliberately strong synthetic bias to expose stale context reuse.
        let [first, second] = if session.lang() == "ru" {
            ["Микрон", "Тензор"]
        } else {
            ["Microvolt", "Nanometer"]
        };
        match (self, enable) {
            (Self::None, _) => {}
            (Self::Sources, true) => session.set_context(&[(first, 2.0), (second, 2.0)], 32.),
            (Self::Sources, false) => session.set_context(&[], 0.),
            (Self::Phrases, true) => session.set_context_phrases(&[first, second], 32.),
            (Self::Phrases, false) => session.set_context_phrases(&[], 0.),
        }
    }
}

#[derive(Clone, Copy)]
enum Stop {
    End,
    Open(Bias, bool),
    Eou,
}

struct Fixture<'a> {
    models: &'a Models,
    language: &'a str,
    low_cpu: bool,
}

impl Fixture<'_> {
    fn trace(&self, pcm: &[f32], block: usize, stop: Stop) -> Result<(usize, String)> {
        // The clock advances with PCM and never during a model call. This
        // removes scheduling jitter and is independent of calls to now().
        let position = Rc::new(Cell::new(0usize));
        let clock = Rc::clone(&position);
        let options = Options {
            low_cpu: self.low_cpu,
            clock: Some(Box::new(move || clock.get() as f64 / RATE as f64)),
            ..Options::default()
        };
        let mut session = Session::new(self.models, self.language, options)
            .map_err(|_| "Session creation failed")?;
        if let Stop::Open(bias, false) = stop {
            bias.apply(&mut session, true);
        }
        let mut trace = Trace::default();
        let prime = [0.; RATE / 5];
        position.set(prime.len());
        trace.record(b'I', prime.len(), session.push(&prime));

        let mut used = 0;
        let mut found = matches!(stop, Stop::End);
        for part in pcm.chunks(block) {
            used += part.len();
            position.set(prime.len() + used);
            let events = session.push(part);
            let at_boundary = match stop {
                Stop::End => false,
                Stop::Open(..) => events
                    .iter()
                    .any(|e| matches!(e, Event::Partial { open, .. } if !open.is_empty())),
                Stop::Eou => events.iter().any(|e| matches!(e, Event::Eou { .. })),
            };
            trace.record(b'P', part.len(), events);
            if at_boundary {
                // No PCM after the context change. Any cache hit here must
                // account for both the context graph and the final beam.
                if let Stop::Open(bias, enable) = stop {
                    bias.apply(&mut session, enable);
                }
                found = true;
                break;
            }
        }
        if !found {
            return Err("No expected open-word or end-of-turn event in the speech fixture");
        }
        trace.record(b'F', 0, session.finish());
        if !session.finish().is_empty() || !session.push(&[0.; FRAME]).is_empty() {
            return Err("Completed session emitted additional events");
        }
        Ok((used, trace.hashes()))
    }

    fn group(&self, pcm: &[f32], output: &mut Vec<String>) -> Result<()> {
        // 1-3. Full recording with 0, 400 and 1500 ms of added silence.
        let mut padded = pcm.to_vec();
        for tail_ms in [0, 400, 1500] {
            padded.resize(pcm.len() + tail_ms * RATE / 1000, 0.);
            output.push(self.trace(&padded, BLOCK, Stop::End)?.1);
        }
        // 4-5. Short utterance and a single large detector-style drain.
        output.push(self.trace(&pcm[..RATE * 4 / 5], BLOCK, Stop::End)?.1);
        output.push(self.trace(pcm, pcm.len(), Stop::End)?.1);
        // 6. Two turns, with a forced cut and resumed left context.
        padded.resize(pcm.len() + 16 * RATE / 5, 0.);
        padded.extend_from_slice(&pcm[..3 * RATE / 2]);
        output.push(self.trace(&padded, 5120, Stop::End)?.1);
        // 7. End at the first EOU decision without additional audio.
        output.push(self.trace(&padded, FRAME, Stop::Eou)?.1);
        // 8-9. Finish immediately after a live full pass, then with the
        // last frame short by one sample so finish() must drain it first.
        let (used, exact) = self.trace(pcm, FRAME, Stop::Open(Bias::None, true))?;
        output.push(exact);
        output.push(self.trace(&pcm[..used - 1], FRAME, Stop::End)?.1);
        // 10-13. Install, then clear both variants of context at the
        // boundary. Each is a separate session; no context leaks between runs.
        for bias in [Bias::Sources, Bias::Phrases] {
            for enable in [true, false] {
                output.push(self.trace(pcm, FRAME, Stop::Open(bias, enable))?.1);
            }
        }
        Ok(())
    }
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.len() != 2 || RATE != 16000 {
        return Err(USAGE);
    }
    let models = SpeechModel::Files(args[1].clone().into())
        .load()
        .map_err(|_| "TinyASR or VAD load failed")?;
    let mut output = Vec::new();
    for language in ["ru", "en"] {
        let bytes = fs::read(Path::new(&args[0]).join(format!("{language}.pcm")))
            .map_err(|_| "PCM fixture missing")?;
        let (samples, rest) = bytes.as_chunks::<2>();
        if samples.len() < 3 * RATE / 2 || !rest.is_empty() || bytes.starts_with(b"RIFF") {
            return Err("Expected at least 1.5 seconds of raw PCM16LE");
        }
        let pcm: Vec<f32> = samples
            .iter()
            .map(|s| f32::from(i16::from_le_bytes(*s)) / 32768.)
            .collect();
        for low_cpu in [false, true] {
            Fixture {
                models: &models,
                language,
                low_cpu,
            }
            .group(&pcm, &mut output)?;
        }
    }
    // Never leave a partial baseline when one of the scenarios fails.
    println!("{}", output.join("\n"));
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}

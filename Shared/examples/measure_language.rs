//! Offline, balanced RU/EN FLEURS evaluation. Run from the repository root:
//! cargo run --release --manifest-path Shared/Cargo.toml --example measure_language -- DIR test 64
//! DIR/{ru,en}/{dev,test} contains rows.tsv and its unpacked WAVs. Only totals
//! are printed. The opposite fallback prevents a guess from passing as a detection.
use dicktator_core::{
    LANGUAGES, Models,
    language::{DetectorModel, LanguageModel, SpeechChunk, StreamingDetector},
    studio::SpeechModel,
};
use serde_json::json;
use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    ops::Range,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Instant,
};
use tinyasr::VadState;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const USAGE: &str = "measure_language <fleurs-directory> <dev|test> [pairs]";
const FRAME: usize = 512;

fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    for row in fs::read_to_string(dir.join("rows.tsv"))?.lines() {
        let name = row.split('\t').nth(1).ok_or("Missing WAV column")?;
        let path = Path::new(name);
        if !matches!(
            path.components().collect::<Vec<_>>().as_slice(),
            [Component::Normal(_)]
        ) || !name.ends_with(".wav")
            || !seen.insert(name.to_owned())
            || !fs::symlink_metadata(dir.join(path))?.is_file()
        {
            return Err("Expected unique, unpacked WAV basenames".into());
        }
        paths.push(dir.join(path));
    }
    Ok(paths)
}

struct Clip {
    audio: Vec<f32>,
    speech: Range<usize>,
}

impl Clip {
    fn read(models: &Models, path: &Path) -> Result<Self> {
        let file = hound::WavReader::open(path)?;
        let spec = file.spec();
        if spec.channels != 1 || spec.sample_rate != 16_000 {
            return Err("Expected 16 kHz mono".into());
        }
        let audio = match spec.sample_format {
            hound::SampleFormat::Float => file
                .into_samples::<f32>()
                .collect::<hound::Result<Vec<_>>>()?,
            hound::SampleFormat::Int => file
                .into_samples::<i16>()
                .map(|s| s.map(|v| f32::from(v) / 32768.0))
                .collect::<hound::Result<Vec<_>>>()?,
        };
        if audio.iter().any(|s| !s.is_finite()) {
            return Err("Non-finite PCM".into());
        }
        let mut state = VadState::new();
        let mut start = None;
        let mut end = 0;
        for (i, frame) in audio.as_chunks::<FRAME>().0.iter().enumerate() {
            let p = models.voice_activity().chunk(&mut state, frame);
            if p > 0.5 {
                start.get_or_insert(i * FRAME);
            }
            if p > 0.35 {
                end = (i + 1) * FRAME;
            }
        }
        let start = start.ok_or("No speech in FLEURS sample")?;
        Ok(Self {
            audio,
            speech: start..end,
        })
    }

    // Artificial hard cut, including mid-word splices. This is a turn-taking
    // stress test, not a test of overlapping speakers.
    fn turn(&self) -> &[f32] {
        let voice = &self.audio[self.speech.clone()];
        &voice[..voice.len().min(56_000)]
    }
}

#[derive(Default)]
struct Stats {
    runs: usize,
    first_right: usize,
    unknown: usize,
    majority: usize,
    exact: usize,
    samples: usize,
    wrong: usize,
    audio: usize,
    elapsed_us: u128,
    delays: Vec<usize>,
}

impl Stats {
    fn run(
        &mut self,
        models: &Models,
        lid: &Arc<LanguageModel>,
        pcm: &[f32],
        first: usize,
        spans: &[Range<usize>],
    ) -> Result<()> {
        let start = Instant::now();
        let mut detector = StreamingDetector::new(models, Arc::clone(lid), LANGUAGES[1 - first])?;
        let mut sent = 0;
        let mut missed = [0; 2];
        let mut record = |chunk: SpeechChunk<'_>| {
            let end = sent + chunk.pcm.len();
            if chunk.start_sample != sent as u64 || pcm.get(sent..end) != Some(chunk.pcm) {
                return Err("Lost, repeated or altered PCM");
            }
            for (i, span) in spans.iter().enumerate() {
                if chunk.language != LANGUAGES[first ^ i] {
                    missed[i] += end.min(span.end).saturating_sub(sent.max(span.start));
                }
            }
            sent = end;
            Ok(())
        };
        let mut decision = None;
        for (i, frame) in pcm.chunks(FRAME).enumerate() {
            detector.push(frame, &mut record)?;
            if let Some(lang) = detector.active_language() {
                decision.get_or_insert((lang, ((i + 1) * FRAME).min(pcm.len())));
            }
        }
        detector.finish(record)?;
        if let Some(lang) = detector.active_language() {
            decision.get_or_insert((lang, pcm.len()));
        }
        if sent != pcm.len() {
            return Err("Missing final samples".into());
        }
        self.elapsed_us += start.elapsed().as_micros();
        self.runs += 1;
        self.audio += pcm.len();
        self.samples += spans.iter().map(Range::len).sum::<usize>();
        self.wrong += missed.iter().sum::<usize>();
        self.exact += usize::from(missed == [0, 0]);
        self.majority += usize::from(spans.iter().zip(missed).all(|(s, n)| 2 * n < s.len()));
        if let Some((language, at)) = decision {
            self.first_right += usize::from(language == LANGUAGES[first]);
            self.delays.push(at.saturating_sub(spans[0].start) / 16);
        } else {
            self.unknown += 1;
        }
        Ok(())
    }

    fn print(mut self, test: &str) {
        self.delays.sort_unstable();
        let percentile = |q: usize| {
            self.delays
                .get((self.delays.len() * q).div_ceil(100).saturating_sub(1))
        };
        println!(
            "{}",
            json!({
                "scenario": test, "runs": self.runs, "first_correct": self.first_right,
                "unknown": self.unknown, "majority_every_turn": self.majority,
                "all_samples_correct": self.exact, "labeled_samples": self.samples,
                "wrong_samples": self.wrong, "audio_ms": self.audio / 16,
                "detector_us": self.elapsed_us, "first_p50_ms": percentile(50),
                "first_p95_ms": percentile(95),
            })
        );
    }
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let root = PathBuf::from(args.next().ok_or(USAGE)?);
    let split = args
        .next()
        .filter(|v| v == "dev" || v == "test")
        .ok_or(USAGE)?;
    let [ru, en] = LANGUAGES.map(|lang| files(&root.join(lang).join(&split)));
    let corpus = [ru?, en?];
    let available = corpus[0].len().min(corpus[1].len());
    let count = match args.next() {
        Some(n) => n.to_str().ok_or(USAGE)?.parse::<usize>()?,
        None => available,
    };
    if count == 0 || count > available || args.next().is_some() {
        return Err(USAGE.into());
    }
    let models = SpeechModel::Files(".build/Models".into()).load()?;
    let start = Instant::now();
    let lid = DetectorModel::Files(".build/Models".into()).load()?;
    println!(
        "{}",
        json!({"pairs": count, "tinylid_load_us": start.elapsed().as_micros()})
    );
    let mut results = BTreeMap::<String, Stats>::new();
    for index in 0..count {
        let clips = [
            Clip::read(&models, &corpus[0][index])?,
            Clip::read(&models, &corpus[1][index])?,
        ];
        for (first, clip) in clips.iter().enumerate() {
            let mut evaluate = |test, pcm: &[f32], spans: &[Range<usize>]| {
                results
                    .entry(test)
                    .or_default()
                    .run(&models, &lid, pcm, first, spans)
            };
            evaluate(
                "full".into(),
                &clip.audio,
                std::slice::from_ref(&clip.speech),
            )?;
            for ms in [500, 1000, 2000, 4000] {
                let start = clip.speech.start.saturating_sub(1024);
                let end = (clip.speech.start + ms * 16).min(clip.speech.end);
                let span = (clip.speech.start - start)..(end - start);
                evaluate(
                    format!("prefix_{ms}ms"),
                    &clip.audio[start..end],
                    std::slice::from_ref(&span),
                )?;
            }
            for gap in [0, 100, 400] {
                let mut pcm = clip.turn().to_vec();
                let end = pcm.len();
                let next = end + gap * 16;
                pcm.resize(next, 0.);
                pcm.extend_from_slice(clips[1 - first].turn());
                evaluate(format!("switch_{gap}ms"), &pcm, &[0..end, next..pcm.len()])?;
            }
        }
    }
    for (test, stats) in results {
        stats.print(&test);
    }
    Ok(())
}

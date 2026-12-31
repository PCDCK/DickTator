//! QA-only warm decoder benchmark. Copy to Shared/examples/ on either preview.
//! Build normally on Preview 2. On Preview 1 use cargo rustc with -- --cfg preview1.
//! Input is public test speech in s16le mono 16 kHz ru.pcm and en.pcm. No audio devices,
//! sleeping, network, transcription text or filesystem paths in benchmark output.
//! The 50 ms capture cadence is simulated. Only decoder calls are timed.
//! Usage: measure_release_latency <pcm-dir> <speech-dir> [repeats] [manual|auto|all] [ru|en] [raw.tsv]
#![allow(unexpected_cfgs)] // preview1 is a rustc switch local to this temporary example.

#[cfg(not(preview1))]
use dicktator_core::language::{AutoDecoder, DetectorModel, Dictation, LanguageModel};
use dicktator_core::{Decoder, Models, SAMPLE_RATE, studio::SpeechModel};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    hint::black_box,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

const VERSION: &str = if cfg!(preview1) { "p1" } else { "p2" };
const RATE: usize = SAMPLE_RATE as usize;
const BLOCK: usize = RATE / 20;
const CADENCE: Duration = Duration::from_millis(50);
const USAGE: &str =
    "measure_release_latency <pcm-dir> <speech-dir> [repeats] [manual|auto|all] [ru|en] [raw.tsv]";
type Result<T> = std::result::Result<T, &'static str>;

struct Runtime {
    asr: Arc<Models>,
    #[cfg(not(preview1))]
    lid: Option<Arc<LanguageModel>>,
}

struct Case {
    first: &'static str,
    last: &'static str,
    clip: &'static str,
    tail_ms: usize,
    samples: Vec<f32>,
    fingerprint: String,
}

fn read_pcm(file: &Path) -> Result<Vec<u8>> {
    let bytes = fs::read(file).map_err(|_| "Cannot read PCM fixture")?;
    if bytes.len() < RATE * 3 || !bytes.len().is_multiple_of(2) || bytes.starts_with(b"RIFF") {
        return Err("Expected at least 1500 ms of raw 16 kHz mono PCM16-LE");
    }
    if bytes.iter().all(|&b| b == 0) {
        return Err("Silent fixture");
    }
    Ok(bytes)
}

fn cases(root: &Path, mixed: bool) -> Result<Vec<Case>> {
    let ru = read_pcm(&root.join("ru.pcm"))?;
    let en = read_pcm(&root.join("en.pcm"))?;
    let mut cases = Vec::new();
    for (first, last, lead, end) in [
        ("ru", "ru", &[][..], ru.as_slice()),
        ("en", "en", &[][..], en.as_slice()),
        ("ru", "en", ru.as_slice(), en.as_slice()),
        ("en", "ru", en.as_slice(), ru.as_slice()),
    ] {
        if !mixed && first != last {
            continue;
        }
        // Keep a complete leading utterance for each switch. Do not trim,
        // rescale, or insert extra silence between the two source fixtures.
        for (clip, n) in [
            ("800", RATE * 8 / 5),
            ("1500", RATE * 3),
            ("full", end.len()),
        ] {
            for tail_ms in [0, 400, 1500] {
                let mut bytes = Vec::with_capacity(lead.len() + n + tail_ms * RATE / 500);
                bytes.extend_from_slice(lead);
                bytes.extend_from_slice(&end[..n]);
                bytes.resize(bytes.len() + tail_ms * RATE / 500, 0);
                let fingerprint = format!("{:x}", Sha256::digest(&bytes));
                let samples = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|s| f32::from(i16::from_le_bytes(*s)) / 32768.)
                    .collect();
                cases.push(Case {
                    first,
                    last,
                    clip,
                    tail_ms,
                    samples,
                    fingerprint,
                });
            }
        }
    }
    Ok(cases)
}

#[derive(Default)]
struct Queue {
    pending: Duration,
    before_last: Duration,
    peak_wait: Duration,
    last: Duration,
    peak_push: Duration,
    pushes: Duration,
    over_50: usize,
}

impl Queue {
    // At arrival the worker could have processed up to this many samples'
    // worth of earlier work. Idle capacity never accumulates as credit.
    fn push(&mut self, frames: usize, cost: Duration) {
        let interval = Duration::from_nanos(frames as u64 * 1_000_000_000 / RATE as u64);
        let wait = self.pending.saturating_sub(interval);
        self.before_last = wait;
        self.peak_wait = self.peak_wait.max(wait);
        self.pending = wait + cost;
        self.last = cost;
        self.peak_push = self.peak_push.max(cost);
        self.pushes += cost;
        self.over_50 += usize::from(cost > CADENCE);
    }
}

struct Run {
    init: Duration,
    queue: Queue,
    finish: Duration,
    chars: usize,
    language: &'static str,
}

impl Run {
    fn release(&self) -> Duration {
        self.queue.pending + self.finish
    }
}

struct Job<'a> {
    case: &'a Case,
    auto: bool,
    fallback: &'static str,
    runs: Vec<Run>,
}

impl Job<'_> {
    fn measure(&self, runtime: &Runtime) -> Result<Run> {
        let start = Instant::now();
        #[cfg(preview1)]
        let mut decoder =
            Decoder::new(&runtime.asr, self.case.first).map_err(|_| "Manual decoder failed")?;
        #[cfg(not(preview1))]
        let mut decoder = if self.auto {
            let lid = runtime.lid.as_ref().ok_or("No TinyLID")?;
            Dictation::Auto(AutoDecoder::new(&runtime.asr, lid.clone(), self.fallback)?)
        } else {
            Dictation::Manual(
                Decoder::new(&runtime.asr, self.case.first).map_err(|_| "Manual decoder failed")?,
            )
        };
        // The decoder starts at key-down. Its construction and priming can
        // overlap the first audio block, but any excess delays that block.
        let init = start.elapsed();
        let mut queue = Queue {
            pending: init,
            ..Queue::default()
        };
        for block in self.case.samples.chunks(BLOCK) {
            let clock = Instant::now();
            #[cfg(preview1)]
            let draft = decoder.push(block);
            #[cfg(not(preview1))]
            let draft = decoder.try_push(block)?;
            let cost = clock.elapsed();
            drop(black_box(draft));
            queue.push(block.len(), cost);
        }
        let clock = Instant::now();
        #[cfg(preview1)]
        let (text, lang) = (decoder.finish(), Some(self.case.first));
        #[cfg(not(preview1))]
        let (text, lang) = decoder.try_finish()?;
        let finish = clock.elapsed();
        Ok(Run {
            init,
            queue,
            finish,
            chars: text.trim().chars().count(),
            language: match lang {
                Some("ru") => "ru",
                Some("en") => "en",
                _ => "-",
            },
        })
    }

    fn key(&self) -> String {
        let c = self.case;
        let mode = if self.auto { "auto" } else { "manual" };
        let hint = if self.auto { self.fallback } else { "-" };
        let n = c.samples.len();
        let last_frames = (n - 1) % BLOCK + 1;
        format!(
            "{VERSION}\t{mode}\t{hint}\t{}\t{}\t{}\t{}\t{n}\t{last_frames}\t{}",
            c.first, c.last, c.clip, c.tail_ms, c.fingerprint
        )
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}

fn percentile(runs: &[Run], p: usize, metric: fn(&Run) -> Duration) -> f64 {
    let mut values: Vec<_> = runs.iter().map(metric).collect();
    values.sort_unstable();
    ms(values[(p * values.len()).div_ceil(100) - 1])
}

fn report(jobs: &[Job<'_>], raw: Option<PathBuf>) -> io::Result<()> {
    const KEY: &str = "preview\tmode\tfallback\tfirst\tlast\tlast_clip_ms\ttail_ms\tframes\tlast_frames\tpcm_sha256";
    let mut out = BufWriter::new(io::stdout().lock());
    let mut raw = raw
        .map(fs::File::create_new)
        .transpose()?
        .map(BufWriter::new);
    if let Some(file) = &mut raw {
        writeln!(
            file,
            "{KEY}\trun\tinit_ms\tpush_sum_ms\tpush_peak_ms\tover_50\tpeak_wait_ms\twait_ms\tlast_push_ms\tfinish_ms\trelease_ms\tchars\tfinal_lang"
        )?;
    }
    writeln!(
        out,
        "{KEY}\tn\tfinish_p50_ms\tfinish_p95_ms\tfinish_max_ms\trelease_p50_ms\trelease_p95_ms\trelease_max_ms\twait_max_ms\tlast_push_p50_ms\tpush_peak_ms\tblocks_over_50\tempty\tfinal_lang_match"
    )?;
    for job in jobs {
        let key = job.key();
        let runs = &job.runs;
        let q = |p, metric| percentile(runs, p, metric);
        let finish = |r: &Run| r.finish;
        writeln!(
            out,
            "{key}\t{}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{}\t{}\t{}",
            runs.len(),
            q(50, finish),
            q(95, finish),
            q(100, finish),
            q(50, Run::release),
            q(95, Run::release),
            q(100, Run::release),
            q(100, |r| r.queue.before_last),
            q(50, |r| r.queue.last),
            q(100, |r| r.queue.peak_push),
            runs.iter().map(|r| r.queue.over_50).sum::<usize>(),
            runs.iter().filter(|r| r.chars == 0).count(),
            runs.iter().filter(|r| r.language == job.case.last).count()
        )?;
        if let Some(file) = &mut raw {
            for (i, r) in runs.iter().enumerate() {
                let b = &r.queue;
                writeln!(
                    file,
                    "{key}\t{}\t{:.6}\t{:.6}\t{:.6}\t{}\t{:.6}\t{:.6}\t{:.6}\t{:.6}\t{:.6}\t{}\t{}",
                    i + 1,
                    ms(r.init),
                    ms(b.pushes),
                    ms(b.peak_push),
                    b.over_50,
                    ms(b.peak_wait),
                    ms(b.before_last),
                    ms(b.last),
                    ms(r.finish),
                    ms(r.release()),
                    r.chars,
                    r.language
                )?;
            }
        }
    }
    if let Some(file) = raw.as_mut() {
        file.flush()?;
    }
    out.flush()
}

fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if !(2..=6).contains(&args.len()) || RATE != 16000 {
        return Err(USAGE);
    }
    let n = args
        .get(2)
        .map(|s| s.to_str().ok_or(USAGE)?.parse::<usize>().map_err(|_| USAGE))
        .transpose()?
        .unwrap_or(5);
    if n == 0 {
        return Err(USAGE);
    }
    let mode = args
        .get(3)
        .and_then(|s| s.to_str())
        .unwrap_or(if cfg!(preview1) { "manual" } else { "all" });
    if !matches!(mode, "manual" | "auto" | "all") || cfg!(preview1) && mode != "manual" {
        return Err(USAGE);
    }
    let fallback = match args.get(4).and_then(|s| s.to_str()) {
        Some("ru") | None => "ru",
        Some("en") => "en",
        _ => return Err(USAGE),
    };
    let cases = cases(Path::new(&args[0]), mode != "manual")?;
    let runtime = Runtime {
        asr: SpeechModel::Files(args[1].clone().into())
            .load()
            .map_err(|_| "TinyASR load failed")?,
        #[cfg(not(preview1))]
        lid: if mode == "manual" {
            None
        } else {
            Some(
                DetectorModel::Files(args[1].clone().into())
                    .load()
                    .map_err(|_| "TinyLID load failed")?,
            )
        },
    };
    let mut jobs = Vec::new();
    for case in &cases {
        for auto in [false, true] {
            if (auto && mode == "manual") || (!auto && (mode == "auto" || case.first != case.last))
            {
                continue;
            }
            jobs.push(Job {
                case,
                auto,
                fallback,
                runs: Vec::new(),
            });
        }
    }
    // Warm up each language and both switch directions. Alternate order
    // across passes to avoid consistently favoring one mode.
    for job in &jobs {
        if job.case.clip == "full" && job.case.tail_ms == 0 {
            job.measure(&runtime)?;
        }
    }
    for i in 0..n {
        if i > 0 {
            jobs.reverse();
        }
        for job in &mut jobs {
            let row = job.measure(&runtime)?;
            job.runs.push(row);
        }
    }
    if n.is_multiple_of(2) {
        jobs.reverse();
    }
    report(&jobs, args.get(5).map(PathBuf::from))
        .map_err(|_| "Output unavailable or raw TSV already exists")
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("{err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worker_debt_drains_but_idle_time_never_accumulates() {
        let ms = Duration::from_millis;
        let mut q = Queue {
            pending: ms(60),
            ..Queue::default()
        };
        q.push(800, ms(70));
        assert_eq!(q.before_last, ms(10));
        assert_eq!(q.pending, ms(80));
        q.push(800, ms(15));
        assert_eq!(q.before_last, ms(30));
        assert_eq!(q.pending, ms(45));
        q.push(800, ms(2));
        assert_eq!(q.pending, ms(2));
        q.push(16, ms(3));
        assert_eq!(q.before_last, ms(1));
        assert_eq!(q.pending, ms(4));
        assert_eq!(q.over_50, 1);
        assert_eq!(q.peak_wait, ms(30));
        let run = Run {
            queue: q,
            init: ms(60),
            finish: ms(9),
            chars: 1,
            language: "ru",
        };
        assert_eq!(run.release(), ms(13));
    }
}

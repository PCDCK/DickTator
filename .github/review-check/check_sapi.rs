//! Replay speech synthesized on this runner. No capture devices or project files.
use dicktator_core::{
    SAMPLE_RATE,
    language::{DetectorModel, StreamingDetector},
    studio::{AUTO, Assets, Config, Mode, Snapshot, SpeechModel, SpokenLanguage, Studio, Track},
};
use std::{
    env, fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const TIMEOUT: Duration = Duration::from_secs(60);
fn read_pcm(path: PathBuf) -> Result<Vec<f32>> {
    let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (samples, tail) = bytes.as_chunks::<2>();
    if samples.is_empty() || !tail.is_empty() {
        return Err(format!("Expected signed 16-bit PCM: {}", path.display()).into());
    }
    Ok(samples
        .iter()
        .map(|s| f32::from(i16::from_le_bytes(*s)) / 32768.)
        .collect())
}

fn normalized(text: &str) -> String {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn finished(studio: &Studio) -> Result<Snapshot> {
    let start = Instant::now();
    loop {
        let state = studio.snapshot();
        if !state.error.is_empty() {
            return Err(state.error.into());
        }
        if state.done {
            return Ok(state);
        }
        if start.elapsed() >= TIMEOUT {
            return Err(format!("Studio timeout at {} ms", state.duration_ms).into());
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    let root = PathBuf::from(&args[1]);
    let models = SpeechModel::Files(root.clone()).load()?;
    let lid = DetectorModel::Files(root.clone()).load()?;
    let input = read_pcm(PathBuf::from(&args[2]))?;
    let first =
        "hello how are you the weather is nice today this is a test of local voice recognition";
    let mut lang_bad = 0;
    let mut text_bad = 0;
    // Four Silero frames around the captured alignment. Try the exact 16 kHz
    // samples and a first-order 48k loopback resampling approximation.
    let offsets: &[usize] = &[40, 56, 114, 120, 39, 41, 55, 57, 113, 115, 119, 121];
    let trials = offsets.len();
    for &trial in offsets {
        let lead = 6740 + trial;
        let mut pcm = vec![0f32; lead * 16];
        for (j, x) in pcm.iter_mut().enumerate().take((lead - 500) * 16) {
            if j < 2400 * 16 || j >= 3880 * 16 {
                *x = 0.073 * (std::f32::consts::TAU * 520. * ((j % 16000) as f32) / 16000.).sin();
            }
        }
        if trial % 2 == 0 {
            pcm.extend_from_slice(&input)
        } else {
            pcm.extend(input.windows(2).map(|b| (b[0] * 2. + b[1]) / 3.));
        }
        pcm.resize(pcm.len() + 20000, 0.);
        let mut detector = StreamingDetector::new(&models, lid.clone(), "ru")?;
        let mut changes = Vec::new();
        let mut on_piece = |piece: dicktator_core::language::SpeechChunk| {
            if changes
                .last()
                .is_none_or(|&(_, language)| language != piece.language)
            {
                changes.push((piece.start_sample / 16, piece.language));
            }
            Ok(())
        };
        detector.push(&pcm, &mut on_piece)?;
        detector.finish(&mut on_piece)?;
        let config = Config {
            mode: Mode::Live,
            tracks: vec![Track {
                name: "SAPI".into(),
                language: AUTO.into(),
            }],
            translate: false,
            output: None,
            input: None,
            fallback_language: Some(SpokenLanguage::Russian),
            text: String::new(),
            initial_gain: vec![],
            audio_track: None,
        };
        let studio = Studio::start(
            config,
            Assets {
                speech: SpeechModel::Files(root.clone()),
                translations: PathBuf::new(),
            },
        )?;
        for block in pcm.chunks(3200) {
            assert!(studio.feed(0, SAMPLE_RATE, 1, block));
        }
        studio.stop();
        finished(&studio)?;
        let cues = studio.cues();
        let language = cues
            .iter()
            .all(|cue| cue.language == Some(SpokenLanguage::English));
        let text = cues
            .iter()
            .map(|cue| normalized(&cue.original))
            .collect::<Vec<_>>()
            .join(" ");
        if !language {
            lang_bad += 1
        }
        if text != first {
            text_bad += 1
        }
        if !language || text != first || cfg!(target_os = "windows") {
            let times: Vec<_> = cues
                .iter()
                .map(|c| {
                    (
                        c.start,
                        c.end,
                        c.language.unwrap().code(),
                        c.original.as_str(),
                    )
                })
                .collect();
            println!("Probe {trial} acoustic={changes:?} cues={times:?}");
        }
    }
    println!(
        "Replay {} total {trials} wrong language {lang_bad} different words {text_bad}",
        &args[3]
    );
    Ok(())
}

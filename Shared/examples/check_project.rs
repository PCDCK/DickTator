//! End-to-end check with two synthetic (never personal) 16 kHz s16le inputs.
//! Run from the repository root. An optional second argument imports a file.
use dicktator_core::studio::{Assets, Config, Mode, SpeechModel, Studio, Track};
use std::{
    env, fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

fn assets() -> Assets {
    Assets {
        speech: SpeechModel::Files(".build/Models".into()),
        translations: "Vendor/Models".into(),
    }
}
fn track(label: &str, language: &str) -> Track {
    Track {
        name: label.into(),
        language: language.into(),
    }
}
fn wait(session: &Studio) {
    let start = Instant::now();
    while !session.snapshot().done {
        assert!(start.elapsed() < Duration::from_secs(90), "timeout");
        thread::sleep(Duration::from_millis(25));
    }
    let state = session.snapshot();
    assert!(state.error.is_empty(), "{}", state.error);
    assert!(state.count > 0);
    for cue in &state.recent {
        assert!(cue.start < cue.end);
        assert!(!cue.translated.is_empty());
    }
}
fn load(path: &Path) -> Vec<f32> {
    fs::read(path)
        .unwrap()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|x| i16::from_le_bytes(*x) as f32 / 32768.)
        .collect()
}
fn main() {
    let folder = PathBuf::from(env::args_os().nth(1).expect("synthetic fixture directory"));
    let out = folder.canonicalize().unwrap().join("studio-test");
    let config = Config {
        mode: Mode::Record,
        translate: true,
        text: String::new(),
        tracks: vec![track("Микрофон", "ru"), track("Player", "en")],
        input: None,
        output: Some(out.clone()),
    };
    if let Some(input) = env::args_os().nth(2) {
        let imported = Studio::start(
            Config {
                mode: Mode::File,
                input: Some(input.into()),
                tracks: vec![track("Audio", "ru")],
                ..config
            },
            assets(),
        )
        .unwrap();
        wait(&imported);
        println!(
            "{} ms · {} · {}",
            imported.snapshot().duration_ms,
            imported.text(false).trim(),
            imported.text(true).trim()
        );
        assert!(imported.text(false).to_lowercase().contains("привет"));
        return;
    }
    let mut russian = load(&folder.join("ru.pcm"));
    let mut english = load(&folder.join("en.pcm"));
    let len = russian.len().max(english.len()) + 24000;
    russian.resize(len, 0.);
    english.resize(len, 0.);
    let record = Studio::start(config.clone(), assets()).unwrap();
    record.pause(true);
    assert!(record.feed(0, 16000, 1, &[1.; 800]));
    let elapsed = record.snapshot().duration_ms;
    thread::sleep(Duration::from_millis(70));
    assert_eq!(record.snapshot().duration_ms, elapsed);
    record.pause(false);
    let mut draft = false;
    let start = Instant::now();
    for (i, (left, right)) in russian.chunks(800).zip(english.chunks(800)).enumerate() {
        thread::sleep(Duration::from_millis((i as u64 + 1) * 50).saturating_sub(start.elapsed()));
        assert!(record.feed(0, 16000, 1, left));
        let stereo: Vec<f32> = right.iter().flat_map(|x| [*x, *x]).collect();
        assert!(record.feed(1, 16000, 2, &stereo));
        draft |= record
            .snapshot()
            .meters
            .iter()
            .any(|m| !m.draft.is_empty() && !m.translated.is_empty());
    }
    record.stop();
    wait(&record);
    assert!(draft, "no live translation");
    let state = record.snapshot();
    assert!(state.meters.iter().all(|m| m.active));
    assert!(!record.feed(0, 16000, 1, &[1.; 800]));
    let dir = state.folder.unwrap();
    println!(
        "Captured {} ms and {} cues in {}",
        state.duration_ms,
        state.count,
        dir.display()
    );
    let text = record.text(false).to_lowercase();
    println!("{text}{}", record.text(true));
    assert!(text.contains("привет") && text.contains("hello"));
    assert!(record.text(true).to_lowercase().contains("weather"));
    for ext in ["vtt", "srt", "txt"] {
        let ru = fs::read_to_string(dir.join(format!("ru.{ext}")))
            .unwrap()
            .to_lowercase();
        let en = fs::read_to_string(dir.join(format!("en.{ext}")))
            .unwrap()
            .to_lowercase();
        assert!(ru.contains("привет") && !ru.contains("hello"));
        assert!(en.contains("weather") && en.contains("hello"));
    }
    let mut lengths = vec![];
    for i in 0..2 {
        let file = dir.join(format!("track-0{}.wav", i + 1));
        let reader = hound::WavReader::open(&file).unwrap();
        assert_eq!(reader.spec().channels, (i + 1) as u16);
        lengths.push(reader.duration());
        let imported = Studio::start(
            Config {
                mode: Mode::File,
                input: Some(file),
                tracks: vec![config.tracks[i].clone()],
                ..config.clone()
            },
            assets(),
        )
        .unwrap();
        wait(&imported);
        let one = imported.text(false).to_lowercase();
        assert!(one.contains(if i == 0 { "привет" } else { "hello" }));
        let first = imported.export(&out).unwrap();
        let other = imported.export(&out).unwrap();
        assert_ne!(first, other);
        for suffix in ["txt", "srt", "vtt"] {
            for stem in ["transcript", "translation"] {
                let f = format!("{stem}.{suffix}");
                assert!(fs::metadata(dir.join(&f)).unwrap().len() > 10);
                assert_eq!(
                    fs::read(first.join(&f)).unwrap(),
                    fs::read(other.join(&f)).unwrap()
                );
            }
        }
    }
    assert_eq!(lengths[0], lengths[1]);
    let live = Studio::start(
        Config {
            mode: Mode::Live,
            ..config
        },
        assets(),
    )
    .unwrap();
    for block in russian.chunks(800) {
        assert!(live.feed(0, 16000, 1, block));
    }
    live.stop();
    wait(&live);
    assert!(live.snapshot().folder.is_none());
    println!(
        "OK · pause, stereo, simultaneous speech, translation, live privacy, reimport and export"
    );
}

use super::{Cue, Mode, Result, Track, audio::sample};
use hound::{SampleFormat, WavSpec, WavWriter};
use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};
use time::OffsetDateTime;

const SAVE: &str = "Не удалось сохранить результат. Проверь доступ к папке и место на диске.";

pub fn create_folder(parent: &Path) -> Result<PathBuf> {
    if !parent.is_absolute() {
        return Err("Выбери папку для результата");
    }
    fs::create_dir_all(parent).map_err(|_| SAVE)?;
    let now = OffsetDateTime::now_utc();
    let stem = format!(
        "DickTator-{}-{:02}-{:02}-{:02}{:02}{:02}Z",
        now.year(),
        now.month() as u8,
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    );
    for i in 0..10000 {
        let name = if i == 0 {
            stem.clone()
        } else {
            format!("{stem}-{i}")
        };
        let path = parent.join(name);
        let dir = fs::DirBuilder::new();
        #[cfg(unix)]
        let dir = {
            use std::os::unix::fs::DirBuilderExt;
            let mut dir = dir;
            dir.mode(0o700);
            dir
        };
        match dir.create(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(SAVE),
        }
    }
    Err(SAVE)
}

fn create(path: &Path) -> Result<File> {
    let mut options = File::options();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|_| SAVE)
}

pub struct Wave {
    file: Option<WavWriter<BufWriter<File>>>,
    folder: PathBuf,
    track: usize,
    spec: WavSpec,
    part: usize,
    frames: u32,
    flushed: u32,
}

pub(super) fn wave_name(track: usize, part: usize) -> String {
    let suffix = if part == 1 {
        String::new()
    } else {
        format!("-{part:03}")
    };
    format!("track-{:02}{suffix}.wav", track + 1)
}

impl Wave {
    pub fn new(folder: &Path, track: usize, rate: u32, channels: usize) -> Result<Self> {
        let mut wave = Self {
            file: None,
            folder: folder.to_owned(),
            track,
            spec: WavSpec {
                channels: channels as u16,
                sample_rate: rate,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            },
            part: 0,
            frames: 0,
            flushed: 0,
        };
        wave.rollover()?;
        Ok(wave)
    }

    // One hour per file keeps stereo 192 kHz below the RIFF limit.
    fn rollover(&mut self) -> Result<()> {
        self.finish()?;
        self.part += 1;
        let name = wave_name(self.track, self.part);
        let out = BufWriter::with_capacity(65536, create(&self.folder.join(name))?);
        self.file = Some(WavWriter::new(out, self.spec).map_err(|_| SAVE)?);
        self.frames = 0;
        self.flushed = 0;
        Ok(())
    }

    pub fn write(&mut self, mut pcm: &[f32]) -> Result<()> {
        let limit = self.spec.sample_rate * 3600;
        let n = self.spec.channels as usize;
        while !pcm.is_empty() {
            if self.frames == limit {
                self.rollover()?;
            }
            let len = pcm.len().min((limit - self.frames) as usize * n);
            let file = self.file.as_mut().ok_or(SAVE)?;
            for &v in &pcm[..len] {
                file.write_sample((sample(v) * 32768.).round() as i16)
                    .map_err(|_| SAVE)?;
            }
            self.frames += (len / n) as u32;
            pcm = &pcm[len..];
            // Periodically refresh the WAV header, not just the buffered PCM.
            if self.frames - self.flushed >= self.spec.sample_rate {
                file.flush().map_err(|_| SAVE)?;
                self.flushed = self.frames;
            }
        }
        Ok(())
    }

    pub fn finish(&mut self) -> Result<()> {
        if let Some(file) = self.file.take() {
            file.finalize().map_err(|_| SAVE)?;
        }
        Ok(())
    }
}

fn timestamp(ms: u64, vtt: bool) -> String {
    format!(
        "{:02}:{:02}:{:02}{}{:03}",
        ms / 3_600_000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        if vtt { '.' } else { ',' },
        ms % 1000
    )
}

// In a bilingual conversation simply reversing each speaker's language still
// yields a mixed-language conversation. Also offer a complete RU and EN file.
#[derive(Clone, Copy)]
pub(super) enum Language {
    Original,
    Translation,
    All(&'static str),
}

impl Language {
    fn line<'a>(self, cue: &'a Cue, tracks: &[Track]) -> &'a str {
        let translated = match self {
            Self::Original => false,
            Self::Translation => true,
            Self::All(target) => tracks[cue.track].language != target,
        };
        if translated {
            &cue.translated
        } else {
            &cue.original
        }
    }
}

pub(super) fn text(cues: &[Cue], tracks: &[Track], language: Language, timing: bool) -> String {
    let mut out = String::new();
    for c in cues {
        let line = language.line(c, tracks);
        if line.is_empty() {
            continue;
        }
        if timing {
            let _ = write!(out, "[{}] ", timestamp(c.start, true));
        }
        if tracks.len() > 1 {
            let _ = write!(out, "{} · ", tracks[c.track].name);
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn subtitles(cues: &[Cue], tracks: &[Track], language: Language, vtt: bool) -> String {
    let mut out = if vtt {
        String::from("WEBVTT\n\n")
    } else {
        String::new()
    };
    let mut number = 0;
    for c in cues {
        let line = language.line(c, tracks);
        if line.is_empty() {
            continue;
        }
        number += 1;
        if !vtt {
            let _ = writeln!(out, "{number}");
        }
        let _ = writeln!(
            out,
            "{} --> {}",
            timestamp(c.start, vtt),
            timestamp(c.end, vtt)
        );
        let line = if tracks.len() > 1 {
            format!("{} · {line}", tracks[c.track].name)
        } else {
            line.to_owned()
        };
        let safe = line
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let _ = writeln!(out, "{safe}\n");
    }
    out
}

pub(super) fn write_file(folder: &Path, name: &str, data: &str) -> Result<()> {
    let mut file = create(&folder.join(name))?;
    file.write_all(data.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|_| SAVE)
}

pub fn save(
    folder: &Path,
    mode: Mode,
    tracks: &[Track],
    cues: &[Cue],
    duration_ms: u64,
) -> Result<()> {
    if mode == Mode::Record {
        let mut names = String::new();
        for (i, track) in tracks.iter().enumerate() {
            for part in 1.. {
                let name = wave_name(i, part);
                if !folder.join(&name).try_exists().map_err(|_| SAVE)? {
                    break;
                }
                let start = timestamp((part as u64 - 1) * 3_600_000, true);
                let _ = writeln!(
                    names,
                    "{name} · {start} · {} · {}",
                    track.name, track.language
                );
            }
        }
        write_file(folder, "tracks.txt", &names)?;
    }
    let mut outputs = vec![
        (Language::Original, "transcript"),
        (Language::Translation, "translation"),
    ];
    if tracks.iter().any(|t| t.language != tracks[0].language)
        && !cues.is_empty()
        && cues.iter().all(|c| !c.translated.is_empty())
    {
        outputs.extend([(Language::All("ru"), "ru"), (Language::All("en"), "en")]);
    }
    for (lang, name) in outputs {
        let content = if mode == Mode::Text {
            super::document::text(cues, matches!(lang, Language::Translation))
        } else {
            text(cues, tracks, lang, true)
        };
        if content.is_empty() {
            continue;
        }
        write_file(folder, &format!("{name}.txt"), &content)?;
        if mode != Mode::Text {
            for (ext, vtt) in [("srt", false), ("vtt", true)] {
                write_file(
                    folder,
                    &format!("{name}.{ext}"),
                    &subtitles(cues, tracks, lang, vtt),
                )?;
            }
        }
    }
    if mode != Mode::Text {
        super::archive::save(folder, mode, duration_ms, tracks, cues)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_language_per_export_across_both_speakers() {
        let tracks = [
            Track {
                name: "A".into(),
                language: "ru".into(),
            },
            Track {
                name: "B".into(),
                language: "en".into(),
            },
        ];
        let cues = [
            Cue {
                track: 0,
                start: 0,
                end: 1200,
                original: "Привет".into(),
                translated: "Hi".into(),
            },
            Cue {
                track: 1,
                start: 900,
                end: 2100,
                original: "Good morning".into(),
                translated: "Доброе утро".into(),
            },
        ];
        let folder = create_folder(&std::env::temp_dir()).unwrap();
        save(&folder, Mode::Live, &tracks, &cues, 5000).unwrap();
        for ext in ["txt", "srt", "vtt"] {
            let read =
                |name: &str| fs::read_to_string(folder.join(format!("{name}.{ext}"))).unwrap();
            let ru = read("ru");
            let en = read("en");
            assert!(
                ru.contains("A · Привет")
                    && ru.contains("B · Доброе утро")
                    && !ru.contains("Good morning")
            );
            assert!(
                en.contains("A · Hi") && en.contains("B · Good morning") && !en.contains("Привет")
            );
            assert!(read("transcript").contains("A · Привет"));
            assert!(read("translation").contains("A · Hi"));
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[ignore = "writes and removes 55 MiB of synthetic audio"]
    fn closes_the_first_hour_and_indexes_both_parts() {
        let folder = create_folder(&std::env::temp_dir()).unwrap();
        let mut wave = Wave::new(&folder, 0, 8000, 1).unwrap();
        let buffer = [0.125f32; 8000];
        for _ in 0..3599 {
            wave.write(&buffer).unwrap();
        }
        wave.write(&buffer[..7999]).unwrap();
        wave.write(&[-0.25, 0.5, -0.5]).unwrap();
        wave.finish().unwrap();
        let tracks = [Track {
            name: "Mic".into(),
            language: "en".into(),
        }];
        save(&folder, Mode::Record, &tracks, &[], 3_600_001).unwrap();
        let mut first = hound::WavReader::open(folder.join("track-01.wav")).unwrap();
        assert_eq!(first.duration(), 3600 * 8000);
        first.seek(first.duration() - 1).unwrap();
        assert_eq!(first.samples::<i16>().next().unwrap().unwrap(), -8192);
        drop(first);
        let mut second = hound::WavReader::open(folder.join("track-01-002.wav")).unwrap();
        assert_eq!(second.duration(), 2);
        assert_eq!(
            second
                .samples::<i16>()
                .collect::<std::result::Result<Vec<_>, _>>()
                .unwrap(),
            [16384, -16384]
        );
        drop(second);
        let names = fs::read_to_string(folder.join("tracks.txt")).unwrap();
        assert!(names.contains("track-01-002.wav · 01:00:00.000 · Mic · en"));
        fs::remove_dir_all(folder).unwrap();
    }
    #[test]
    fn subtitle_format_and_source_labels() {
        let tracks = vec![
            Track {
                name: "Mic".into(),
                language: "ru".into(),
            },
            Track {
                name: "A < B".into(),
                language: "en".into(),
            },
        ];
        let cues = vec![Cue {
            track: 1,
            start: 3661002,
            end: 3663999,
            original: "Hello & hi".into(),
            translated: "Привет".into(),
        }];
        assert_eq!(
            subtitles(&cues, &tracks, Language::Original, true),
            "WEBVTT\n\n01:01:01.002 --> 01:01:03.999\nA &lt; B · Hello &amp; hi\n\n"
        );
        assert_eq!(
            subtitles(&cues, &tracks, Language::Translation, false),
            "1\n01:01:01,002 --> 01:01:03,999\nA &lt; B · Привет\n\n"
        );
    }
}

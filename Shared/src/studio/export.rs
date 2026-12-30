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
        match fs::create_dir(&path) {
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
        let suffix = if self.part == 1 {
            String::new()
        } else {
            format!("-{:03}", self.part)
        };
        let name = format!("track-{:02}{suffix}.wav", self.track + 1);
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

pub fn text(cues: &[Cue], tracks: &[Track], translated: bool, timing: bool) -> String {
    let mut out = String::new();
    for c in cues {
        let line = if translated {
            &c.translated
        } else {
            &c.original
        };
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

fn subtitles(cues: &[Cue], tracks: &[Track], translated: bool, vtt: bool) -> String {
    let mut out = if vtt {
        String::from("WEBVTT\n\n")
    } else {
        String::new()
    };
    let mut number = 0;
    for c in cues {
        let line = if translated {
            &c.translated
        } else {
            &c.original
        };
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
            line.clone()
        };
        let safe = line
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let _ = writeln!(out, "{safe}\n");
    }
    out
}

fn write_file(folder: &Path, name: &str, data: &str) -> Result<()> {
    let mut file = create(&folder.join(name))?;
    file.write_all(data.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|_| SAVE)
}

pub fn save(folder: &Path, mode: Mode, tracks: &[Track], cues: &[Cue]) -> Result<()> {
    if mode == Mode::Record {
        let mut names = String::new();
        for (i, track) in tracks.iter().enumerate() {
            let _ = writeln!(
                names,
                "track-{:02}.wav · {} · {}",
                i + 1,
                track.name,
                track.language
            );
        }
        write_file(folder, "tracks.txt", &names)?;
    }
    for (lang, name) in [(false, "transcript"), (true, "translation")] {
        let content = text(cues, tracks, lang, mode != Mode::Text);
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
            subtitles(&cues, &tracks, false, true),
            "WEBVTT\n\n01:01:01.002 --> 01:01:03.999\nA &lt; B · Hello &amp; hi\n\n"
        );
        assert_eq!(
            subtitles(&cues, &tracks, true, false),
            "1\n01:01:01,002 --> 01:01:03,999\nA &lt; B · Привет\n\n"
        );
    }
}

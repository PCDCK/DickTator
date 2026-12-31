//! Bounded, seekable stereo review of completed recordings and imports.
//! The native clients own the output devices and pull audio on worker queues.
//! Speech models and capture devices are never opened by the player.
use super::{
    Mode, Result, Studio,
    audio::{AudioFile, FORMAT, Resampler, sample},
    export::wave_name,
};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

const HOUR: u64 = 3_600_000;
const ERROR: &str = "Не удалось открыть запись. Проверь, что файлы на месте.";

struct NextPart {
    folder: PathBuf,
    track: usize,
    number: usize,
}

struct Source {
    file: AudioFile,
    next: Option<NextPart>,
    filters: Vec<Resampler>,
    pending: VecDeque<f32>,
    ended: bool,
}

impl Source {
    fn single(path: &Path, start: u64, selected: Option<u32>) -> Result<Self> {
        Ok(Self {
            file: AudioFile::open(path, start, selected)?,
            next: None,
            filters: Vec::new(),
            pending: VecDeque::new(),
            ended: false,
        })
    }

    fn recorded(folder: &Path, track: usize, start: u64) -> Result<Self> {
        let part = (start / HOUR) as usize + 1;
        let path = folder.join(wave_name(track, part));
        if !super::archive::regular_file(&path) {
            return Err(ERROR);
        }
        let mut source = Self::single(&path, start % HOUR, None)?;
        source.next = Some(NextPart {
            folder: folder.into(),
            track,
            number: part + 1,
        });
        Ok(source)
    }

    fn decode(&mut self) -> Result<()> {
        let format = self.file.read()?;
        if let Some((rate, channels)) = format {
            if let Some(f) = self.filters.first() {
                if f.channels != channels || f.rate != rate {
                    return Err(FORMAT);
                }
            } else {
                // Duplicate mono, preserve stereo. Downmix multichannel
                // imports so center-channel dialogue remains audible.
                for c in 0..if channels == 2 { 2 } else { 1 } {
                    let pick = (channels == 2).then_some(c);
                    self.filters.push(Resampler::for_channel(
                        rate,
                        channels,
                        Playback::RATE,
                        pick,
                    )?);
                }
            }
        }
        let end = format.is_none();
        if !self.filters.is_empty() {
            let left = self.filters[0].convert(&self.file.raw, end);
            let right = self
                .filters
                .get_mut(1)
                .map(|f| f.convert(&self.file.raw, end));
            self.pending.reserve(left.len() * 2);
            self.pending.extend(
                left.iter()
                    .zip(right.as_ref().unwrap_or(&left))
                    .flat_map(|(&a, &b)| [a, b]),
            );
        }
        if end {
            if let Some(next) = &mut self.next {
                let path = next.folder.join(wave_name(next.track, next.number));
                if super::archive::regular_file(&path) {
                    self.file = AudioFile::open(&path, 0, None)?;
                    self.filters.clear();
                    next.number += 1;
                    return Ok(());
                }
            }
            self.ended = true;
        }
        Ok(())
    }

    fn mix(&mut self, output: &mut [f32]) -> Result<usize> {
        while self.pending.len() < output.len() && !self.ended {
            self.decode()?;
        }
        let n = self.pending.len().min(output.len());
        for (v, x) in output.iter_mut().zip(self.pending.drain(..n)) {
            *v += x;
        }
        Ok(n)
    }
}

pub struct Playback {
    sources: Vec<Source>,
}

impl Studio {
    /// None plays the whole mix. A source index isolates that WAV track.
    /// Opening/decoding can block on file I/O. Call from a worker only.
    pub fn playback(&self, start_ms: u64, track: Option<usize>) -> Result<Playback> {
        let view = self.snapshot();
        if !view.done
            || track.is_some_and(|i| i >= self.tracks.len())
            || start_ms >= view.duration_ms
        {
            return Err(ERROR);
        }
        let sources = match self.mode {
            Mode::Record => {
                let folder = view.folder.as_deref().ok_or(ERROR)?;
                (0..self.tracks.len())
                    .filter(|&i| track.is_none_or(|t| t == i))
                    .map(|i| Source::recorded(folder, i, start_ms))
                    .collect::<Result<Vec<_>>>()?
            }
            Mode::File => vec![Source::single(
                self.input.as_deref().ok_or(ERROR)?,
                start_ms,
                self.audio_track,
            )?],
            Mode::Live | Mode::Text => return Err(ERROR),
        };
        Ok(Playback { sources })
    }
}

impl Playback {
    pub const RATE: u32 = 48_000;
    pub const CHANNELS: usize = 2;

    /// Writes interleaved float stereo. Returns a frame count, zero at EOF.
    pub fn read(&mut self, buffer: &mut [f32]) -> Result<usize> {
        if buffer.is_empty() || buffer.len() > 65536 || !buffer.len().is_multiple_of(Self::CHANNELS)
        {
            return Err(FORMAT);
        }
        buffer.fill(0.);
        let mut size = 0;
        for source in &mut self.sources {
            size = size.max(source.mix(buffer)?);
        }
        let gain = 1. / self.sources.len() as f32;
        for value in &mut buffer[..size] {
            *value = sample(*value * gain);
        }
        Ok(size / Self::CHANNELS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::export::{Wave, create_folder};
    use std::fs;

    #[test]
    fn seek_mix_solo_and_rollover_preserve_their_channels() {
        let folder = create_folder(&std::env::temp_dir()).unwrap();
        let mut a = Wave::new(&folder, 0, 48000, 2).unwrap();
        let mut b = Wave::new(&folder, 1, 16000, 1).unwrap();
        let stereo = [0.25, -0.25].repeat(24000);
        a.write(&vec![0.; 48000]).unwrap();
        a.write(&stereo).unwrap();
        b.write(&vec![0.5; 16000]).unwrap();
        a.finish().unwrap();
        b.finish().unwrap();
        {
            let mut player = Playback {
                sources: vec![
                    Source::recorded(&folder, 0, 500).unwrap(),
                    Source::recorded(&folder, 1, 500).unwrap(),
                ],
            };
            let mut data = [0.; 1920];
            assert_eq!(player.read(&mut data).unwrap(), 960);
            assert!((data[200] - 0.375).abs() < 0.0001);
            assert!((data[201] - 0.125).abs() < 0.0001);
            assert!(player.read(&mut data[..7]).is_err());
        }
        fs::copy(folder.join(wave_name(0, 1)), folder.join(wave_name(0, 2))).unwrap();
        for (seek, expected) in [(500, 72000), (HOUR + 500, 24000)] {
            let mut player = Playback {
                sources: vec![Source::recorded(&folder, 0, seek).unwrap()],
            };
            let mut data = [0.; 2002];
            let mut count = player.read(&mut data).unwrap();
            assert_eq!(data[..2], [0.25, -0.25]);
            loop {
                let frames = player.read(&mut data).unwrap();
                if frames == 0 {
                    break;
                }
                count += frames;
            }
            assert_eq!(count, expected);
        }
        fs::remove_dir_all(folder).unwrap();
    }
}

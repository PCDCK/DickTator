use super::{
    Control, Result,
    audio::{self, Resampler},
    export::Wave,
};
use std::{
    path::Path,
    sync::mpsc::{Receiver, RecvTimeoutError, SyncSender},
    time::Duration,
};

pub(super) struct Packet {
    pub track: usize,
    pub rate: u32,
    pub channels: usize,
    pub samples: Vec<f32>,
    pub end: Duration,
    pub timed: bool,
}
pub(super) struct Block {
    pub track: usize,
    pub pcm: Vec<f32>,
}

struct Source {
    envelope: super::waveform::Envelope,
    index: usize,
    frames: u64,
    filter: Resampler,
    wav: Option<Wave>,
    pending: Vec<f32>,
}

impl Source {
    fn new(index: usize, rate: u32, channels: usize, folder: Option<&Path>) -> Result<Self> {
        Ok(Self {
            envelope: super::waveform::Envelope::new(rate, channels),
            index,
            frames: 0,
            filter: Resampler::new(rate, channels)?,
            wav: folder
                .map(|dir| Wave::new(dir, index, rate, channels))
                .transpose()?,
            pending: Vec::new(),
        })
    }
    fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.frames as f64 / self.filter.rate as f64)
    }
    fn write(
        &mut self,
        samples: &[f32],
        end: bool,
        speech: &SyncSender<Block>,
        behind: &mut bool,
    ) -> Result<()> {
        if let Some(wav) = &mut self.wav {
            wav.write(samples)?;
            self.envelope.push(samples);
            if end {
                wav.finish()?;
            }
        }
        self.frames += (samples.len() / self.filter.channels) as u64;
        if !*behind {
            self.pending.extend(self.filter.convert(samples, end));
            if (end || self.pending.len() >= 800) && !self.pending.is_empty() {
                let block = Block {
                    track: self.index,
                    pcm: std::mem::take(&mut self.pending),
                };
                // Keep the source files even if speech inference can't keep up.
                if speech.try_send(block).is_err() {
                    *behind = true;
                }
            }
        }
        Ok(())
    }

    fn pad(
        &mut self,
        until: Duration,
        speech: &SyncSender<Block>,
        behind: &mut bool,
    ) -> Result<()> {
        let target = (until.as_secs_f64() * self.filter.rate as f64).round() as u64;
        let mut gap = target.saturating_sub(self.frames);
        let silence = [0.; 8192];
        while gap > 0 {
            let n = gap.min(4096);
            self.write(
                &silence[..n as usize * self.filter.channels],
                false,
                speech,
                behind,
            )?;
            gap -= n;
        }
        Ok(())
    }

    fn accept(
        &mut self,
        mut packet: Packet,
        speech: &SyncSender<Block>,
        behind: &mut bool,
    ) -> Result<()> {
        if packet.rate != self.filter.rate || packet.channels != self.filter.channels {
            return Err("Формат источника изменился. Запусти запись заново.");
        }
        let frames = packet.samples.len() / packet.channels;
        if frames == 0 {
            return Ok(());
        }
        let start = packet
            .end
            .saturating_sub(Duration::from_secs_f64(frames as f64 / packet.rate as f64));
        // WASAPI loopback can deliver no packets at all while an app is idle.
        // Align the first packet and real gaps. Ignore ordinary scheduler jitter.
        let gap = if packet.timed { 8 } else { 120 };
        if self.frames == 0 || start > self.duration() + Duration::from_millis(gap) {
            self.pad(start, speech, behind)?;
        } else if packet.timed && start.abs_diff(self.duration()) > Duration::from_millis(3) {
            // Independent input and render clocks can differ by tens of ppm.
            // Slew by at most one frame per packet at a low-energy transition.
            // Never drop an entire delayed packet to catch up with another lane.
            nudge(
                &mut packet.samples,
                packet.channels,
                start > self.duration(),
            );
        }
        self.write(&packet.samples, false, speech, behind)
    }
}

fn nudge(samples: &mut Vec<f32>, channels: usize, lengthen: bool) {
    let frames = samples.len() / channels;
    if frames < 16 {
        return;
    }
    let mut best = channels;
    let mut cost = f32::MAX;
    for frame in 1..frames - 1 {
        let i = frame * channels;
        let mut delta = 0.;
        for j in i..i + channels {
            delta += (samples[j - channels] - samples[j]).abs()
                + (samples[j + channels] - samples[j]).abs();
        }
        if delta < cost {
            best = i;
            cost = delta;
            if cost == 0. {
                break;
            }
        }
    }
    if lengthen {
        let old = samples.len();
        samples.resize(old + channels, 0.);
        samples.copy_within(best..old, best + channels);
        for i in best..best + channels {
            samples[i] = (samples[i - channels] + samples[i + channels]) * 0.5;
        }
    } else {
        samples.drain(best..best + channels);
    }
}

pub(super) fn collect(
    control: &Control,
    count: usize,
    folder: Option<&Path>,
    rx: Receiver<Packet>,
    speech: SyncSender<Block>,
    checkpoints: Option<SyncSender<u64>>,
) -> Result<()> {
    let mut sources: Vec<Option<Source>> = (0..count).map(|_| None).collect();
    let mut behind = false;
    let mut checked = Duration::ZERO;
    let mut next_checkpoint = 5_000;
    loop {
        let packet = match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(packet) => Some(packet),
            Err(RecvTimeoutError::Timeout) if !control.stopped() => None,
            Err(_) => break,
        };
        // Idle loopback devices can go minutes between packets. Advance their
        // clocks with silence so speech can finalize and no burst of buffered
        // silence overwhelms inference at stop. Leave room for scheduling jitter.
        let now = packet
            .as_ref()
            .map_or_else(|| control.time().duration(), |p| p.end);
        if now >= checked + Duration::from_millis(100) {
            checked = now;
            let target = now.saturating_sub(Duration::from_millis(200));
            for source in sources.iter_mut().flatten() {
                if source.duration() < target {
                    control.lock().view.meters[source.index].level = 0;
                    source.pad(target, &speech, &mut behind)?;
                }
            }
            // Never let a slow checkpoint or an unavailable disk delay
            // recording. Publish only audio covered by every WAV header.
            if let Some(tx) = &checkpoints
                && now.as_millis() >= u128::from(next_checkpoint)
            {
                let through = sources
                    .iter()
                    .map(|s| {
                        s.as_ref()
                            .and_then(|s| s.wav.as_ref())
                            .map_or(0, Wave::flushed_ms)
                    })
                    .min()
                    .unwrap_or_default();
                if through >= next_checkpoint && tx.try_send(through).is_ok() {
                    next_checkpoint = through + 15_000;
                }
            }
        }
        let Some(packet) = packet else { continue };
        let index = packet.track;
        let peak = packet
            .samples
            .iter()
            .fold(0f32, |p, v| p.max(audio::sample(*v).abs()));
        {
            let mut state = control.lock();
            let meter = &mut state.view.meters[index];
            meter.level = (100. * peak.sqrt()).round() as u8;
            meter.active |= peak > 1e-5;
        }
        let source = match &mut sources[index] {
            Some(s) => s,
            slot => slot.insert(Source::new(index, packet.rate, packet.channels, folder)?),
        };
        source.accept(packet, &speech, &mut behind)?;
        if behind && folder.is_none() {
            return Err("Распознавание не успевает за звуком");
        }
    }
    let mut duration = control.time().duration();
    for src in sources.iter().flatten() {
        duration = duration.max(src.duration());
    }
    control.lock().view.duration_ms = duration.as_millis() as u64;
    let mut rows = Vec::with_capacity(count);
    for (i, src) in sources.into_iter().enumerate() {
        // Keep the same timeline even if a selected app never played any sound.
        let mut src = match src {
            Some(s) => s,
            None if folder.is_some() => Source::new(i, 48000, 2, folder)?,
            None => continue,
        };
        src.pad(duration, &speech, &mut behind)?;
        src.write(&[], true, &speech, &mut behind)?;
        if folder.is_some() {
            rows.push(src.envelope.finish(duration.as_millis() as u64));
        }
    }
    let _ = control.waveform.set(std::sync::Arc::new(rows));
    if behind {
        return Err("Дорожки записаны. Обработай их в «Файлах» для полной расшифровки.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tracks_preserve_leading_silence_and_are_aligned() {
        let (tx, rx) = std::sync::mpsc::sync_channel(64);
        let mut src = Source::new(1, 48000, 2, None).unwrap();
        let mut behind = false;
        src.accept(
            Packet {
                track: 1,
                channels: 2,
                rate: 48000,
                samples: vec![0.5; 9600],
                end: Duration::from_millis(350),
                timed: false,
            },
            &tx,
            &mut behind,
        )
        .unwrap();
        src.pad(Duration::from_secs(1), &tx, &mut behind).unwrap();
        src.write(&[], true, &tx, &mut behind).unwrap();
        assert!(!behind);
        let data: Vec<f32> = rx.try_iter().flat_map(|chunk| chunk.pcm).collect();
        assert_eq!(data.len(), 16000);
        assert!(data[..3950].iter().all(|v| *v == 0.));
        assert!((data[4100] - 0.5).abs() < 0.001);
        assert!(data[5700..].iter().all(|v| *v == 0.));
    }

    #[test]
    fn speech_uses_inverted_stereo_without_rewriting_recorded_audio() {
        use crate::studio::export::create_folder;
        let dir = create_folder(&std::env::temp_dir()).unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let mut source = Source::new(0, 16000, 2, Some(&dir)).unwrap();
        let mut behind = false;
        let input = (0..1607)
            .map(|n| if n % 2 == 0 { 0.5 } else { -0.25 })
            .collect::<Vec<_>>();
        let stereo = input.iter().flat_map(|&v| [v, -v]).collect::<Vec<_>>();
        for packet in stereo.chunks(234) {
            source.write(packet, false, &tx, &mut behind).unwrap();
        }
        source.write(&[], true, &tx, &mut behind).unwrap();
        assert!(!behind);
        let pcm = rx
            .try_iter()
            .flat_map(|block| block.pcm)
            .collect::<Vec<_>>();
        assert_eq!(pcm, input);
        let file = dir.join("track-01.wav");
        let mut wav = hound::WavReader::open(&file).unwrap();
        assert_eq!(wav.spec().channels, 2);
        let recorded = wav
            .samples::<i16>()
            .map(|v| v.unwrap() as f32 / 32768.)
            .collect::<Vec<_>>();
        assert_eq!(recorded, stereo);
        drop(wav);
        let mut imported = Vec::new();
        audio::decode_file(&file, None, |samples, _, _| {
            imported.extend_from_slice(samples);
            Ok(())
        })
        .unwrap();
        assert_eq!(imported, input);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn device_times_preserve_small_gaps_and_limit_clock_drift() {
        let (tx, _rx) = std::sync::mpsc::sync_channel(1);
        // Simulate the file writer without speech so no inference or device
        // speed affects the two clocks. One packet per 100 ms.
        let mut behind = true;
        for skew in [-12_i64, 12] {
            let mut lane = Source::new(0, 16000, 1, None).unwrap();
            for n in 1..=3600 {
                let end = Duration::from_micros((n * (100000 + skew)) as u64);
                lane.accept(
                    Packet {
                        track: 0,
                        rate: 16000,
                        channels: 1,
                        samples: vec![0.2; 1600],
                        end,
                        timed: true,
                    },
                    &tx,
                    &mut behind,
                )
                .unwrap();
                assert!(end.abs_diff(lane.duration()) < Duration::from_millis(4));
            }
            let end = lane.duration() + Duration::from_millis(145);
            lane.accept(
                Packet {
                    track: 0,
                    rate: 16000,
                    channels: 1,
                    samples: vec![0.2; 1600],
                    end,
                    timed: true,
                },
                &tx,
                &mut behind,
            )
            .unwrap();
            assert_eq!(lane.duration(), end);
        }
        let mut stereo = [0.1, -0.2].repeat(64);
        nudge(&mut stereo, 2, true);
        assert_eq!(stereo, [0.1, -0.2].repeat(65));
        nudge(&mut stereo, 2, false);
        assert_eq!(stereo, [0.1, -0.2].repeat(64));
    }
}

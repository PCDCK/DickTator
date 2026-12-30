//! Normalize speech to 16 kHz without resampling the user's recording.
use super::Result;
use crate::SAMPLE_RATE;
use std::f64::consts::PI;
use std::fs::File;
use std::path::Path;
use symphonia::core::{
    codecs::registry::CodecRegistry,
    common::Tier,
    formats::{TrackType, probe::Hint},
    io::MediaSourceStream,
};
use symphonia_opus::OpusDecoder;

const TAPS: usize = 48;
const PHASES: usize = 128;
const HALF: usize = TAPS / 2;
pub const FORMAT: &str = "Неподдерживаемый формат звука";

pub fn sample(v: f32) -> f32 {
    if v.is_finite() { v.clamp(-1., 1.) } else { 0. }
}

/// A windowed-sinc polyphase filter with a rational sample clock. Keep just the
/// overlap between packets. Fractional time never drifts at 44.1 kHz.
pub struct Resampler {
    pub rate: u32,
    pub channels: usize,
    kernel: Vec<[f32; TAPS]>,
    history: Vec<f32>,
    next: usize,
}

impl Resampler {
    pub fn new(rate: u32, channels: usize) -> Result<Self> {
        if !(8_000..=192_000).contains(&rate) || !(1..=32).contains(&channels) {
            return Err(FORMAT);
        }
        let mut kernel = Vec::new();
        if rate != SAMPLE_RATE {
            let cutoff = 0.88 * (SAMPLE_RATE as f64 / rate as f64).min(1.);
            for phase in 0..PHASES {
                let mut row = [0.0; TAPS];
                for (i, w) in row.iter_mut().enumerate() {
                    let x = i as f64 - (HALF - 1) as f64 - phase as f64 / PHASES as f64;
                    let h = if x == 0. {
                        cutoff
                    } else {
                        (PI * x * cutoff).sin() / (PI * x)
                    };
                    let window = 0.5 + 0.5 * (PI * x / HALF as f64).cos();
                    *w = (h * window) as f32;
                }
                let sum: f32 = row.iter().sum();
                for w in &mut row {
                    *w /= sum;
                }
                kernel.push(row);
            }
        }
        Ok(Self {
            rate,
            channels,
            kernel,
            history: vec![0.; HALF - 1],
            next: 0,
        })
    }

    pub fn convert(&mut self, input: &[f32], end: bool) -> Vec<f32> {
        let mono = input
            .chunks_exact(self.channels)
            .map(|frame| frame.iter().copied().map(sample).sum::<f32>() / self.channels as f32);
        if self.rate == SAMPLE_RATE {
            return mono.collect();
        }
        self.history.extend(mono);
        if end {
            self.history.extend([0.; HALF]);
        }
        let hz = SAMPLE_RATE as usize;
        let mut out = Vec::with_capacity(self.history.len() * hz / self.rate as usize + 1);
        while self.next / hz + TAPS <= self.history.len() {
            let start = self.next / hz;
            let filters = &self.kernel[(self.next % hz) * PHASES / hz];
            out.push(sample(
                self.history[start..start + TAPS]
                    .iter()
                    .zip(filters)
                    .map(|(v, w)| v * w)
                    .sum(),
            ));
            self.next += self.rate as usize;
        }
        let used = (self.next / hz).min(self.history.len());
        self.history.drain(..used);
        self.next -= used * hz;
        out
    }
}

/// Stream packets instead of decoding an entire media file into RAM.
pub fn decode_file(
    path: &Path,
    mut emit: impl FnMut(&[f32], u64, Option<u64>) -> Result<()>,
) -> Result<()> {
    let file = File::open(path).map_err(|_| "Не удалось открыть файл")?;
    if !file.metadata().map_err(|_| FORMAT)?.is_file() {
        return Err(FORMAT);
    }
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|x| x.to_str()) {
        hint.with_extension(ext);
    }
    let mut media = symphonia::default::get_probe()
        .probe(&hint, stream, Default::default(), Default::default())
        .map_err(|_| FORMAT)?;
    let track = media
        .default_track(TrackType::Audio)
        .ok_or("В файле нет аудиодорожки")?;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(FORMAT)?;
    let mut codecs = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut codecs);
    codecs.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
    let mut decoder = codecs
        .make_audio_decoder(params, &Default::default())
        .map_err(|_| FORMAT)?;
    let id = track.id;
    let total = track.num_frames;
    let mut raw = Vec::<f32>::new();
    let mut converter: Option<Resampler> = None;
    let mut frames = 0;
    let bad = "Не удалось прочитать всю аудиодорожку";
    while let Some(packet) = media.next_packet().map_err(|_| bad)? {
        if packet.track_id != id {
            continue;
        }
        let audio = decoder.decode(&packet).map_err(|_| bad)?;
        let rate = audio.spec().rate();
        let channels = audio.spec().channels().count();
        let filter = match &mut converter {
            Some(c) if c.rate != rate || c.channels != channels => return Err(FORMAT),
            Some(c) => c,
            None => converter.insert(Resampler::new(rate, channels)?),
        };
        let size = audio.samples_interleaved();
        if size > 16_777_216 {
            return Err(FORMAT);
        }
        raw.resize(size, 0.);
        audio.copy_to_slice_interleaved(&mut raw);
        frames += (size / channels) as u64;
        let samples = filter.convert(&raw, false);
        emit(&samples, frames, total)?;
    }
    if frames == 0 {
        return Err("Аудиодорожка пуста");
    }
    if let Some(mut c) = converter {
        emit(&c.convert(&[], true), frames, total)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleaving_and_invalid_samples() {
        let mut r = Resampler::new(16000, 2).unwrap();
        assert_eq!(
            r.convert(&[1., -1., -2., 0., f32::NAN, 1.], true),
            [0., -0.5, 0.5]
        );
        assert!(Resampler::new(0, 1).is_err());
        assert!(Resampler::new(48000, 0).is_err());
    }

    #[test]
    fn rate_conversion_keeps_time_across_packet_boundaries() {
        for rate in [8000, 16000, 22050, 44100, 48000, 96000, 192000] {
            let input = (0..rate)
                .map(|i| (i as f32 * 0.04).sin())
                .collect::<Vec<_>>();
            let reference = Resampler::new(rate, 1).unwrap().convert(&input, true);
            let mut r = Resampler::new(rate, 1).unwrap();
            let mut result = vec![];
            for chunk in input.chunks(331) {
                result.extend(r.convert(chunk, false));
            }
            result.extend(r.convert(&[], true));
            assert_eq!(result.len(), 16_000, "input {rate}");
            assert_eq!(result, reference);
        }
    }

    #[test]
    fn suppresses_aliases_before_downsampling() {
        let rms = |frequency: f64| {
            let input = (0..48_000)
                .map(|i| (2. * PI * i as f64 * frequency / 48_000.).sin() as f32)
                .collect::<Vec<_>>();
            let out = Resampler::new(48000, 1).unwrap().convert(&input, true);
            (out[30..15970].iter().map(|x| x * x).sum::<f32>() / 15940.).sqrt()
        };
        assert!(rms(1000.) > 0.68);
        assert!(rms(11000.) < 0.01);
    }
}

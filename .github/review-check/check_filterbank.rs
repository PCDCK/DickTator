//! Exercise the actual Kaldi feature code from both builds. No speakers or input devices.
extern crate alloc;
use std::{hint::black_box, time::Instant};
mod par {
    pub fn chunks_mut(buf: &mut [f32], n: usize, _work: usize, f: impl Fn(usize, &mut [f32])) {
        for (i, s) in buf.chunks_mut(n).enumerate() {
            f(i, s)
        }
    }
}
#[path = "p2/Vendor/tinyasr/src/fbank.rs"]
mod after;
#[path = "p1/Vendor/tinyasr/src/fbank.rs"]
mod before;
fn main() {
    let saved = after::Fbank::new();
    let original = before::Fbank::new();
    let mut frames = 0;
    for k in 0..256 {
        let n = 160 + k * 14;
        let samples: Vec<f32> = (0..n)
            .map(|i| match k % 8 {
                0 => 0.,
                1 => -0.,
                2 => {
                    if i + 1 == n {
                        0.15
                    } else {
                        0.
                    }
                }
                3 => {
                    if i == 0 {
                        -0.7
                    } else {
                        0.
                    }
                }
                4 => {
                    if (i / 128) % 3 == 0 {
                        (i as f32 * 0.004).sin()
                    } else {
                        0.
                    }
                }
                5 => (i % 41) as f32 * 1e-6,
                6 => 0.02,
                _ => (i as f32 * 0.2).sin(),
            })
            .collect();
        let end = before::Fbank::num_frames(n);
        assert_eq!(end, after::Fbank::num_frames(n));
        assert_eq!(before::Fbank::num_ready(n), after::Fbank::num_ready(n));
        let old = original.frames(&samples, 0, end);
        let new = saved.frames(&samples, 0, end);
        assert_eq!(old.len(), new.len());
        assert!(
            old.iter()
                .zip(&new)
                .all(|(x, y)| x.to_bits() == y.to_bits())
        );
        frames += end;
    }
    for lang in ["ru", "en"] {
        let mut samples: Vec<f32> = std::fs::read(format!("pcm/{lang}.pcm"))
            .unwrap()
            .chunks_exact(2)
            .map(|x| i16::from_le_bytes([x[0], x[1]]) as f32 / 32768.)
            .collect();
        for (test, tail) in [("unaltered", 0), ("padding", 12800), ("digital_silence", 0)] {
            if test == "digital_silence" {
                samples.fill(0.)
            }
            samples.resize(samples.len() + tail, 0.);
            let end = before::Fbank::num_frames(samples.len());
            let old = original.frames(&samples, 0, end);
            let new = saved.frames(&samples, 0, end);
            assert_eq!(old.len(), new.len());
            assert!(
                old.iter()
                    .zip(&new)
                    .all(|(x, y)| x.to_bits() == y.to_bits())
            );
            frames += end;
            let mut a = vec![];
            let mut b = vec![];
            for pass in 0..10 {
                for fast in [pass % 2 == 0, pass % 2 != 0] {
                    let t = Instant::now();
                    for _ in 0..8 {
                        let out = if fast {
                            saved.frames(black_box(&samples), 0, end)
                        } else {
                            before::Fbank::new().frames(black_box(&samples), 0, end)
                        };
                        black_box(out);
                    }
                    let us = t.elapsed().as_secs_f64() * 125000.;
                    if fast {
                        b.push(us as usize)
                    } else {
                        a.push(us as usize)
                    }
                }
            }
            a.sort();
            b.sort();
            println!(
                "Mel test {lang} {test} median single-thread time in microseconds old={} candidate={}",
                a[4], b[4]
            );
        }
    }
    println!("Bit-matched mel frames {frames} values {}", frames * 80);
}

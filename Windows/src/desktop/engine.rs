//! The model lives on one worker. Every gesture has its own audio and result
//! channels, so cancelling drops even a late result without reusing it.
use super::audio::Capture;
use crate::recognition::{self, Decoder};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

pub enum Event {
    Listening,
    Level(u8),
    Draft(String),
    Finished(String),
    Error(&'static str),
}

pub struct Recording {
    pub events: Receiver<Event>,
    stop: Sender<()>,
    cancelled: Arc<AtomicBool>,
}

impl Recording {
    pub fn finish(&self) {
        let _ = self.stop.send(());
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        // Disconnecting stop wakes the capture thread.
    }
}

struct Job {
    language: &'static str,
    samples: Receiver<Vec<f32>>,
    events: Sender<Event>,
    cancelled: Arc<AtomicBool>,
}

pub struct Engine {
    pub ready: Receiver<bool>,
    jobs: Sender<Job>,
}

impl Engine {
    pub fn load() -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (report, ready) = mpsc::channel();
        thread::spawn(move || {
            let Ok(models) = recognition::load() else {
                let _ = report.send(false);
                return;
            };
            let _ = report.send(true);
            for job in queue {
                if job.cancelled.load(Ordering::Acquire) {
                    continue;
                }
                let Ok(mut decoder) = Decoder::new(&models, job.language) else {
                    let _ = job
                        .events
                        .send(Event::Error("Не удалось начать распознавание"));
                    continue;
                };
                while let Ok(pcm) = job.samples.recv() {
                    if job.cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    if let Some(text) = decoder.push(&pcm) {
                        let _ = job.events.send(Event::Draft(text));
                    }
                }
                if !job.cancelled.load(Ordering::Acquire) {
                    let _ = job.events.send(Event::Finished(decoder.finish()));
                }
            }
        });
        Self { ready, jobs }
    }

    pub fn start(&self, language: &'static str, device: String) -> Option<Recording> {
        let (reports, events) = mpsc::channel();
        let (stop, control) = mpsc::channel();
        // At most 80 batches of ~50 ms. Abort instead of dropping words on overload.
        let (tx, samples) = mpsc::sync_channel(80);
        let cancelled = Arc::new(AtomicBool::new(false));
        self.jobs
            .send(Job {
                language,
                samples,
                events: reports.clone(),
                cancelled: cancelled.clone(),
            })
            .ok()?;
        let recording = Recording {
            events,
            stop,
            cancelled: cancelled.clone(),
        };
        thread::spawn(move || {
            if let Err(reason) = record(&device, control, &tx, &reports) {
                cancelled.store(true, Ordering::Release);
                let _ = reports.send(Event::Error(reason));
            }
            // Only drop the producer after publishing failure/cancellation.
            drop(tx);
        });
        Some(recording)
    }
}

fn record(
    device: &str,
    control: Receiver<()>,
    samples: &SyncSender<Vec<f32>>,
    ui: &Sender<Event>,
) -> Result<(), &'static str> {
    const DEVICE: &str = "Проверь микрофон и разрешения в Windows";
    const BUSY: &str = "Не удалось обработать звук вовремя";
    let mut capture = Capture::open(device).map_err(|_| DEVICE)?;
    let _ = ui.send(Event::Listening);
    let mut last = Instant::now();
    let mut pcm = Vec::with_capacity(960);
    loop {
        let finish = match control.recv_timeout(Duration::from_millis(10)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Ok(()) => true,
        };
        if finish {
            capture.stop().map_err(|_| DEVICE)?;
        }
        capture.read(&mut pcm).map_err(|_| DEVICE)?;
        if pcm.len() >= 800 || (finish && !pcm.is_empty()) {
            let rms = (pcm.iter().map(|v| v * v).sum::<f32>() / pcm.len() as f32).sqrt();
            let _ = ui.send(Event::Level((rms.sqrt() * 180.0).min(100.0) as u8));
            samples
                .try_send(std::mem::take(&mut pcm))
                .map_err(|_| BUSY)?;
            last = Instant::now();
        }
        if last.elapsed() > Duration::from_secs(2) {
            return Err(DEVICE);
        }
        if finish {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "feed a synthetic phrase to a virtual microphone"]
    fn microphone_to_text() {
        let engine = Engine::load();
        assert!(engine.ready.recv_timeout(Duration::from_secs(15)).unwrap());
        let lang = std::env::var("DICKTATOR_TEST_LANG").unwrap();
        let (lang, expected) = match lang.as_str() {
            "ru" => ("ru", "привет"),
            "en" => ("en", "hello"),
            _ => panic!("set DICKTATOR_TEST_LANG to ru or en"),
        };
        let rec = engine.start(lang, String::new()).unwrap();
        assert!(matches!(rec.events.recv().unwrap(), Event::Listening));
        println!("listening");
        let now = Instant::now();
        let mut draft = false;
        let mut signal = false;
        let mut released = false;
        loop {
            if !released && now.elapsed() > Duration::from_secs(6) {
                rec.finish();
                released = true;
            }
            match rec.events.recv_timeout(Duration::from_secs(4)).unwrap() {
                Event::Error(e) => panic!("{e}"),
                Event::Draft(text) => draft |= !text.is_empty(),
                Event::Level(level) => signal |= level > 0,
                Event::Finished(text) => {
                    assert!(released && signal && draft);
                    assert!(text.to_lowercase().contains(expected), "{text}");
                    break;
                }
                Event::Listening => unreachable!(),
            }
        }
    }
}

//! The model lives on one worker. Every gesture has its own audio and result
//! channels, so cancelling drops even a late result without reusing it.
use super::audio::{Capture, DictationMic};
use crate::interface::tr;
use crate::recognition;
use std::{
    sync::{
        Arc, OnceLock,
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
    Language(&'static str),
    Released(Duration),
    Finished(String, Option<&'static str>),
    Error(&'static str),
}

pub struct Recording {
    pub events: Receiver<Event>,
    pub(super) cancelled: Arc<AtomicBool>,
    released: Arc<AtomicBool>,
}

impl Recording {
    // Another non-repeating hotkey is also proof of key-up, even if the
    // capture thread was inside a slow device call when the key went up.
    pub fn release(&self) {
        self.released.store(true, Ordering::Release);
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

struct Job {
    language: &'static str,
    samples: Receiver<Vec<f32>>,
    events: Sender<Event>,
    cancelled: Arc<AtomicBool>,
}

pub const LOADED: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 10;

pub struct Engine {
    pub ready: Receiver<bool>,
    notify: Arc<OnceLock<usize>>,
    jobs: Sender<Job>,
}

impl Engine {
    pub fn load() -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (report, ready) = mpsc::channel();
        let notify = Arc::new(OnceLock::<usize>::new());
        let target = Arc::clone(&notify);
        thread::spawn(move || {
            let model = recognition::load();
            if report.send(model.is_ok()).is_ok()
                && let Some(&hwnd) = target.get()
            {
                // Only wake the window. The result stays on the typed channel.
                unsafe {
                    windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                        hwnd as _, LOADED, 0, 0,
                    );
                }
            }
            let Ok(models) = model else {
                return;
            };
            'jobs: for job in queue {
                if job.cancelled.load(Ordering::Acquire) {
                    continue;
                }
                let mut decoder = match recognition::dictation(&models, job.language) {
                    Ok(decoder) => decoder,
                    Err(reason) => {
                        let _ = job
                            .events
                            .send(Event::Error(crate::interface::diagnostic(reason)));
                        continue;
                    }
                };
                let mut active = None;
                while let Ok(pcm) = job.samples.recv() {
                    if job.cancelled.load(Ordering::Acquire) {
                        break;
                    }
                    let draft = match decoder.try_push(&pcm) {
                        Ok(text) => text,
                        Err(reason) => {
                            let _ = job
                                .events
                                .send(Event::Error(crate::interface::diagnostic(reason)));
                            continue 'jobs;
                        }
                    };
                    if let Some(language) = decoder.active_language()
                        && active != Some(language)
                    {
                        active = Some(language);
                        let _ = job.events.send(Event::Language(language));
                    }
                    if let Some(text) = draft {
                        let _ = job.events.send(Event::Draft(text));
                    }
                }
                if !job.cancelled.load(Ordering::Acquire) {
                    let result = match decoder.try_finish() {
                        // A short utterance may only settle on RU or EN at key-up.
                        Ok((text, language)) => Event::Finished(text, language),
                        Err(reason) => Event::Error(crate::interface::diagnostic(reason)),
                    };
                    let _ = job.events.send(result);
                }
            }
        });
        Self {
            ready,
            jobs,
            notify,
        }
    }

    pub fn notify(&self, window: windows_sys::Win32::Foundation::HWND) {
        let _ = self.notify.set(window as usize);
    }

    pub fn start(
        &self,
        language: &'static str,
        device: DictationMic,
        held: impl Fn() -> bool + Send + 'static,
    ) -> Option<Recording> {
        let started = Instant::now();
        let (reports, events) = mpsc::channel();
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
        let released = Arc::new(AtomicBool::new(false));
        let recording = Recording {
            events,
            released: released.clone(),
            cancelled: cancelled.clone(),
        };
        thread::spawn(move || {
            let held = || !released.load(Ordering::Acquire) && held();
            if let Err(reason) = record(&device, started, held, &cancelled, &tx, &reports) {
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
    device: &DictationMic,
    started: Instant,
    held: impl Fn() -> bool,
    cancelled: &AtomicBool,
    samples: &SyncSender<Vec<f32>>,
    ui: &Sender<Event>,
) -> Result<(), &'static str> {
    fn device_error() -> &'static str {
        tr(
            "Проверь микрофон и разрешения в Windows",
            "Check your microphone and permissions in Windows",
        )
    }
    fn busy_error() -> &'static str {
        tr(
            "Не удалось обработать звук вовремя",
            "Audio could not be processed in time",
        )
    }
    let Some(mut capture) = Capture::open(device, || !cancelled.load(Ordering::Acquire) && held())
        .map_err(|error| {
            if error.code() == windows::Win32::Foundation::E_CHANGED_STATE {
                tr(
                    "Проверь микрофон и нажми ещё раз",
                    "Check your microphone and press again",
                )
            } else {
                device_error()
            }
        })?
    else {
        let _ = ui.send(Event::Released(Duration::ZERO));
        return Ok(());
    };
    let _ = ui.send(Event::Listening);
    let mut last = Instant::now();
    let mut pcm = Vec::with_capacity(960);
    let mut stereo = (capture.channels == 2).then(|| {
        (
            dicktator_core::studio::StereoSpeech::default(),
            Vec::with_capacity(1920),
        )
    });
    loop {
        // A native move/resize loop or a slow accessibility provider must
        // never keep the mic open after key-up. No UI timer is needed here.
        if cancelled.load(Ordering::Acquire) {
            return Ok(());
        }
        let finish = !held();
        if finish {
            let _ = ui.send(Event::Released(started.elapsed()));
            capture.stop().map_err(|_| device_error())?;
        }
        if let Some((mixer, input)) = &mut stereo {
            input.clear();
            capture.read(input).map_err(|_| device_error())?;
            mixer.push(input, finish, &mut pcm);
        } else {
            capture.read(&mut pcm).map_err(|_| device_error())?;
        }
        if pcm.len() >= 800 || (finish && !pcm.is_empty()) {
            let rms = (pcm.iter().map(|v| v * v).sum::<f32>() / pcm.len() as f32).sqrt();
            let _ = ui.send(Event::Level((rms.sqrt() * 180.0).min(100.0) as u8));
            samples
                .try_send(std::mem::take(&mut pcm))
                .map_err(|_| busy_error())?;
            last = Instant::now();
        }
        if last.elapsed() > Duration::from_secs(2) {
            return Err(device_error());
        }
        if finish {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_up_before_capture_does_not_open_the_device() {
        let (tx, _rx) = mpsc::sync_channel(1);
        let (reports, events) = mpsc::channel();
        let cancelled = AtomicBool::new(false);
        record(
            &DictationMic::Selected("nonexistent".into()),
            Instant::now(),
            || false,
            &cancelled,
            &tx,
            &reports,
        )
        .unwrap();
        assert!(matches!(
            events.recv().unwrap(),
            Event::Released(Duration::ZERO)
        ));
    }

    #[test]
    fn dropping_a_recording_cancels_only_its_session() {
        let cancelled = Arc::new(AtomicBool::new(false));
        let (old_tx, events) = mpsc::channel();
        let released = Arc::new(AtomicBool::new(false));
        let old = Recording {
            events,
            cancelled: cancelled.clone(),
            released: released.clone(),
        };
        old.release();
        assert!(released.load(Ordering::Acquire));
        assert!(!cancelled.load(Ordering::Acquire));
        let (_new_tx, other) = mpsc::channel::<Event>();
        drop(old);
        assert!(cancelled.load(Ordering::Acquire));
        assert!(
            old_tx
                .send(Event::Finished("late".into(), Some("en")))
                .is_err()
        );
        assert!(matches!(other.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }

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
        let now = Instant::now();
        let rec = engine
            .start(lang, DictationMic::Selected(String::new()), move || {
                now.elapsed() < Duration::from_secs(6)
            })
            .unwrap();
        assert!(matches!(rec.events.recv().unwrap(), Event::Listening));
        println!("listening");
        let mut draft = false;
        let mut signal = false;
        let mut released = false;
        loop {
            match rec.events.recv_timeout(Duration::from_secs(4)).unwrap() {
                Event::Error(e) => panic!("{e}"),
                Event::Draft(text) => draft |= !text.is_empty(),
                Event::Language(code) => assert_eq!(code, lang),
                Event::Level(level) => signal |= level > 0,
                Event::Released(_) => released = true,
                Event::Finished(text, language) => {
                    assert_eq!(language, Some(lang));
                    assert!(released && signal && draft);
                    assert!(text.to_lowercase().contains(expected), "{text}");
                    break;
                }
                Event::Listening => unreachable!(),
            }
        }
    }
}

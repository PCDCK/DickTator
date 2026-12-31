//! Non-blocking frontend for a Rust studio session. A single MTA worker owns
//! the complete set of WASAPI clients. Every selected source is prepared
//! before opening the first one. All devices are dropped on any failure.
use super::audio::{Capture, Source};
use crate::interface::tr;
use crate::recognition;
use dicktator_core::studio::{Config, Studio};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

type Start = Result<Arc<Studio>, &'static str>;

pub struct Session {
    opening: Option<Receiver<Start>>,
    pub studio: Option<Arc<Studio>>,
    pub stop: Arc<AtomicBool>,
}

fn failed_error() -> &'static str {
    tr("Не удалось начать обработку", "Unable to start processing")
}
fn lost_error() -> &'static str {
    tr(
        "Источник звука отключён. Обнови список и запусти запись заново.",
        "Audio source disconnected. Refresh the list and restart recording.",
    )
}

impl Session {
    pub fn open(config: Config, sources: Vec<Source>) -> Result<Self, &'static str> {
        validate(&config, &sources)?;
        let (ready, waiting) = mpsc::channel::<Start>();
        let stop = Arc::new(AtomicBool::new(false));
        let quit = stop.clone();
        thread::Builder::new()
            .name("studio-capture".into())
            .spawn(move || {
                let setup = || {
                    let mut captures = Vec::new();
                    for source in &sources {
                        if quit.load(Ordering::Acquire) {
                            return Err(tr("Запись отменена", "Recording cancelled"));
                        }
                        captures.push(Capture::prepare(source, false).map_err(
                            |_| match source {
                                Source::Mic(_) => tr(
                                    "Проверь микрофон и доступ к нему в Windows.",
                                    "Check your microphone and permissions in Windows.",
                                ),
                                Source::Speakers => tr(
                                    "Не удалось открыть системное устройство вывода.",
                                    "Unable to open the system output device.",
                                ),
                                Source::Application(_) => tr(
                                    "Приложение недоступно. Включи звук и обнови список.",
                                    "App unavailable. Play sound and refresh the list.",
                                ),
                            },
                        )?);
                    }
                    if quit.load(Ordering::Acquire) {
                        return Err(tr("Запись отменена", "Recording cancelled"));
                    }
                    let studio = Arc::new(Studio::start(config, recognition::assets()?)?);
                    Ok((studio, captures))
                };
                match setup() {
                    Ok((studio, mut captures)) => {
                        if ready.send(Ok(studio.clone())).is_err() {
                            studio.stop();
                            return;
                        }
                        if !captures.is_empty() {
                            let result = record(&studio, &mut captures, &quit);
                            drop(captures);
                            if let Err(message) = result {
                                studio.fail(message);
                            } else {
                                studio.stop();
                            }
                        }
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                    }
                }
            })
            .map_err(|_| failed_error())?;
        Ok(Self {
            opening: Some(waiting),
            studio: None,
            stop,
        })
    }

    pub fn poll(&mut self) -> Result<Option<&Studio>, &'static str> {
        if let Some(rx) = &self.opening {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => Err(failed_error()),
            };
            self.opening = None;
            self.studio = Some(result?);
        }
        Ok(self.studio.as_deref())
    }

    pub fn stop(&self, streams: bool) {
        self.stop.store(true, Ordering::Release);
        if !streams && let Some(studio) = &self.studio {
            studio.stop();
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop(false);
    }
}

fn validate(config: &Config, sources: &[Source]) -> Result<(), &'static str> {
    if config.mode.streams() {
        if sources.is_empty() || sources.len() != config.tracks.len() {
            return Err(tr(
                "Выбери микрофон или звук приложения.",
                "Choose a microphone or app audio.",
            ));
        }
    } else if !sources.is_empty() {
        return Err(tr(
            "Для этой задачи захват звука не требуется.",
            "This task does not use audio capture.",
        ));
    }
    for (i, source) in sources.iter().enumerate() {
        if sources[..i].contains(source) {
            return Err(tr("Источник уже добавлен.", "Source already added."));
        }
    }
    if sources.contains(&Source::Speakers)
        && sources.iter().any(|s| matches!(s, Source::Application(_)))
    {
        return Err(tr(
            "Весь системный звук уже включает приложения. Выбери один вариант.",
            "System audio already includes apps. Choose one source.",
        ));
    }
    Ok(())
}

fn record(studio: &Studio, clients: &mut [Capture], stop: &AtomicBool) -> Result<(), &'static str> {
    let mut last = vec![Instant::now(); clients.len()];
    for (i, client) in clients.iter_mut().enumerate() {
        if stop.load(Ordering::Acquire) || studio.stopping() {
            return Ok(());
        }
        client.start().map_err(|_| lost_error())?;
        if !studio.feed(i, client.rate, client.channels, &[]) {
            return Ok(());
        }
    }
    let mut pcm = Vec::with_capacity(2048);
    while !studio.stopping() {
        let finish = stop.load(Ordering::Acquire);
        if finish {
            for capture in clients.iter_mut() {
                capture.stop().map_err(|_| lost_error())?;
            }
        }
        for (i, client) in clients.iter_mut().enumerate() {
            pcm.clear();
            let age = client.read_timed(&mut pcm).map_err(|_| lost_error())?;
            if !pcm.is_empty() {
                last[i] = Instant::now();
                if !studio.feed_timed(i, client.rate, client.channels, &pcm, age) {
                    return Ok(());
                }
            } else if client.is_microphone() && last[i].elapsed() > Duration::from_secs(3) {
                return Err(tr(
                    "Нет данных от микрофона. Проверь доступ в настройках Windows.",
                    "No microphone input. Check permissions in Windows Settings.",
                ));
            }
        }
        if finish {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dicktator_core::studio::{Mode, Track};

    #[test]
    fn import_cannot_start_capture_and_streams_must_be_unique() {
        let microphone = Source::Mic(String::new());
        let track = Track {
            name: "Mic".into(),
            language: "ru".into(),
        };
        let mut config = Config {
            mode: Mode::File,
            tracks: vec![track.clone()],
            translate: false,
            input: None,
            audio_track: None,
            fallback_language: None,
            initial_gain: vec![],
            output: None,
            text: String::new(),
        };
        assert!(validate(&config, std::slice::from_ref(&microphone)).is_err());
        assert!(validate(&config, &[]).is_ok());
        config.mode = Mode::Live;
        assert!(validate(&config, &[]).is_err());
        config.tracks.push(track);
        assert!(validate(&config, &[microphone.clone(), microphone.clone()]).is_err());
        assert!(validate(&config, &[microphone, Source::Speakers]).is_ok());
    }
}

//! Non-blocking frontend for a Rust studio session. A single MTA worker owns
//! the complete set of WASAPI clients. Every selected source is prepared
//! before opening the first one. All devices are dropped on any failure.
use super::{
    audio::{Capture, Packet, QueueClock, Source, while_requested},
    driver::{Access, Watch, cancelled_error},
};
use crate::interface::tr;
use crate::recognition;
use dicktator_core::{
    language::DetectorModel,
    studio::{AUTO, Config, SpeechModel, Studio},
};
use std::{
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

type Start = Result<Arc<Studio>, &'static str>;

pub struct Session {
    opening: Option<Receiver<Start>>,
    driver: Option<Arc<Watch>>,
    pub studio: Option<Arc<Studio>>,
    pub stop: Arc<OnceLock<Instant>>,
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
    pub(super) fn pending() -> (Self, mpsc::Sender<Start>) {
        let (ready, waiting) = mpsc::channel::<Start>();
        (
            Self {
                opening: Some(waiting),
                driver: None,
                studio: None,
                stop: Arc::new(OnceLock::new()),
            },
            ready,
        )
    }

    pub fn open(config: Config, sources: Vec<Source>) -> Result<Self, &'static str> {
        validate(&config, &sources)?;
        let (mut session, ready) = Self::pending();
        let lease = (!sources.is_empty())
            .then(|| Access::group(&sources).reserve())
            .transpose()?;
        let watch = Arc::new(Watch::new());
        session.driver = lease.as_ref().map(|_| watch.clone());
        let quit = session.stop.clone();
        thread::Builder::new()
            .name("studio-capture".into())
            .spawn(move || {
                let setup = || {
                    let wanted = || quit.get().is_none();
                    let assets = while_requested(&wanted, recognition::assets)?
                        .ok_or_else(cancelled_error)?;
                    if sources.is_empty() {
                        // Imports and saved projects use the regular path.
                        // Opening a project doesn't require speech models.
                        return Ok((Arc::new(Studio::start(config, assets)?), Vec::new()));
                    }
                    let requested = || wanted() && watch.opening();
                    // Resolve process overlap before opening even the mic.
                    // A stop during enumeration wins over a late conflict.
                    while_requested(&requested, || super::loopback::check_sources(&sources))?
                        .ok_or_else(cancelled_error)?;
                    // Warm the shared, verified embedded weights before the
                    // first Start. Leave no model I/O on the packet hot path.
                    while_requested(&requested, recognition::load)?.ok_or_else(cancelled_error)?;
                    if config.tracks.iter().any(|t| t.language == AUTO)
                        && let SpeechModel::Embedded { lid, .. } = &assets.speech
                    {
                        while_requested(&requested, || DetectorModel::Embedded(lid).load())?
                            .ok_or_else(cancelled_error)?;
                    }
                    let (origin, captures) = start_inputs(
                        &sources,
                        &requested,
                        |source| {
                            Capture::prepare(source, &requested).map_err(|_| match source {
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
                            })
                        },
                        |client| client.start().map_err(|_| lost_error()),
                    )?;
                    // Claim the active state before creating any files. A Stop
                    // before this point cancels opening. A later one must drain
                    // and publish the project even if the UI hasn't polled yet.
                    watch.progress()?;
                    if !wanted() {
                        return Err(cancelled_error());
                    }
                    let studio =
                        Studio::start_with_input_clock(config, assets, origin, Some(quit.clone()))?;
                    for (i, client) in captures.iter().enumerate() {
                        if !studio.feed(i, client.rate, client.channels, &[]) {
                            // A worker can already have failed (e.g. full disk).
                            // Deliver its error and recovery path to the UI.
                            break;
                        }
                    }
                    Ok((Arc::new(studio), captures))
                };
                match setup() {
                    Ok((studio, mut captures)) => {
                        if ready.send(Ok(studio.clone())).is_err() {
                            studio.stop();
                        }
                        if !captures.is_empty() {
                            let result = record(&studio, &mut captures, &quit, &watch);
                            drop(captures);
                            drop(lease);
                            if let Err(message) = watch.finish().and(result) {
                                studio.fail(message);
                            } else {
                                studio.stop();
                            }
                        }
                    }
                    Err(error) => {
                        let error = if lease.is_some() {
                            watch.finish().err().unwrap_or(error)
                        } else {
                            error
                        };
                        drop(lease);
                        let _ = ready.send(Err(error));
                    }
                }
            })
            .map_err(|_| failed_error())?;
        Ok(session)
    }

    pub fn poll(&mut self) -> Result<Option<&Studio>, &'static str> {
        let failure = self
            .driver
            .as_ref()
            .and_then(|watch| watch.poll(self.stop.get().is_some()));
        if failure.is_some() {
            self.stop.get_or_init(Instant::now);
        }
        if let Some(rx) = &self.opening {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) if failure.is_none() => return Ok(None),
                Err(_) => Err(failure.unwrap_or_else(failed_error)),
            };
            self.opening = None;
            self.studio = Some(result?);
        }
        // A started recording can already have files. Let the normal core
        // flush and recovery path finish even if a driver never returns.
        if let (Some(error), Some(studio)) = (failure, &self.studio) {
            if !studio.stopping() {
                studio.fail(error);
            }
            self.driver = None;
        }
        Ok(self.studio.as_deref())
    }

    pub fn stop(&self, streams: bool) {
        self.stop.get_or_init(Instant::now);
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
        config.validate()?;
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

// Own the whole group until success. On failure or stop, Drop closes every
// already-started client before the UI can retry using the same device.
fn start_inputs<T>(
    sources: &[Source],
    requested: &impl Fn() -> bool,
    mut prepare: impl FnMut(&Source) -> Result<T, &'static str>,
    mut start: impl FnMut(&mut T) -> Result<(), &'static str>,
) -> Result<(Instant, Vec<T>), &'static str> {
    // A blocked loopback must never hold a live microphone. Reorder
    // driver calls only, keeping the original mixer and WAV indices.
    let mut order: Vec<_> = (0..sources.len()).collect();
    order.sort_by_key(|&i| matches!(sources[i], Source::Mic(_)));
    let mut prepared: Vec<_> = sources.iter().map(|_| None).collect();
    for &i in &order {
        let input = while_requested(requested, || prepare(&sources[i]))?;
        prepared[i] = Some(input.ok_or_else(cancelled_error)?);
    }
    let mut clients: Vec<_> = prepared.into_iter().flatten().collect();
    // Include packets queued while later clients are starting.
    let origin = Instant::now();
    for i in order {
        while_requested(requested, || start(&mut clients[i]))?.ok_or_else(cancelled_error)?;
    }
    Ok((origin, clients))
}

struct Input {
    track: usize,
    rate: u32,
    channels: usize,
    clock: QueueClock,
    last: Instant,
    last_idle: Instant,
    stale: usize,
}

impl Input {
    fn new(track: usize, rate: u32, channels: usize, clock: QueueClock) -> Self {
        let last = Instant::now();
        Self {
            track,
            rate,
            channels,
            clock,
            last,
            last_idle: last,
            stale: 0,
        }
    }

    // Silence is per endpoint. Never move the microphone's no-data
    // deadline or infer silence from another track's progress.
    fn drained(&mut self, checked: Instant, idle: bool) -> Option<Instant> {
        let through = self.clock.drained(checked);
        if !idle
            || checked.saturating_duration_since(self.last.max(self.last_idle))
                < Duration::from_millis(100)
        {
            return None;
        }
        self.last_idle = Instant::now();
        Some(through)
    }

    fn drain(
        &mut self,
        studio: &Studio,
        watch: &Watch,
        pcm: &mut Vec<f32>,
        finish: bool,
        stop: &OnceLock<Instant>,
        mut read: impl FnMut(&mut Vec<f32>) -> windows::core::Result<Packet>,
    ) -> Result<bool, &'static str> {
        let mut samples = 0;
        // A stopped endpoint must drain to empty, including packets after
        // a discarded one. Bound even a faulty driver reporting data forever.
        for index in 0..256 {
            if !finish && samples >= 32_768 {
                return Ok(true);
            }
            pcm.clear();
            let checked = Instant::now();
            let packet = read(pcm).map_err(|_| lost_error())?;
            watch.progress()?;
            samples += pcm.len();
            let age = match packet {
                Packet::Empty => {
                    // Only a clean, empty poll qualifies. Stop can arrive
                    // inside GetNextPacketSize, long after the pass began.
                    let idle = index == 0 && !finish && stop.get().is_none();
                    if let Some(through) = self.drained(checked, idle) {
                        studio.confirm_idle(self.track, through);
                    }
                    return Ok(true);
                }
                Packet::Skipped => continue,
                Packet::Untimed(_) => None,
                Packet::Timed(stamp) => {
                    let Some(age) = self.clock.age(stamp) else {
                        self.stale += pcm.len() / self.channels;
                        if self.stale >= 3 * self.rate as usize {
                            return Err(tr(
                                "Некорректные метки времени. Проверь аудиоустройство.",
                                "Invalid timestamps. Check your audio device.",
                            ));
                        }
                        continue;
                    };
                    Some(age)
                }
            };
            self.stale = 0;
            self.last = Instant::now();
            if !studio.feed_device(
                self.track,
                self.rate,
                self.channels,
                pcm,
                age,
                self.clock.max_delay(),
            ) {
                return Ok(false);
            }
        }
        Err(lost_error())
    }
}

fn record(
    studio: &Studio,
    clients: &mut [Capture],
    stop: &OnceLock<Instant>,
    watch: &Watch,
) -> Result<(), &'static str> {
    let mut inputs: Vec<_> = clients
        .iter()
        .enumerate()
        .map(|(i, client)| Input::new(i, client.rate, client.channels, client.queue))
        .collect();
    let mut pcm = Vec::with_capacity(2048);
    while !studio.stopping() {
        let finish = stop.get().is_some();
        if finish {
            for capture in clients.iter_mut() {
                capture.stop().map_err(|_| lost_error())?;
                watch.progress()?;
            }
        }
        for (input, client) in inputs.iter_mut().zip(clients.iter_mut()) {
            if !input.drain(studio, watch, &mut pcm, finish, stop, |pcm| {
                client.read_until(pcm, stop)
            })? {
                return Ok(());
            }
            if stop.get().is_none()
                && client.is_microphone()
                && input.last.elapsed() > Duration::from_secs(3)
            {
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
    use super::super::audio::{frames_until, qpc_now};
    use super::*;
    use dicktator_core::studio::{Mode, Track};
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn idle_reports_keep_the_buffer_guard_and_do_not_extend_the_mic_deadline() {
        let ms = Duration::from_millis;
        for (frames, guard) in [(Some(9600), 400), (None, 3000)] {
            let mut input = Input::new(1, 48_000, 2, QueueClock::new(frames, 48_000));
            let checked = Instant::now();
            input.last = checked - ms(100);
            input.last_idle = checked - ms(300);
            assert_eq!(input.drained(checked - ms(1), true), None);
            assert_eq!(input.drained(checked, false), None);
            assert_eq!(input.drained(checked, true), Some(checked - ms(guard)));
            let sent = input.last_idle;
            assert_eq!(input.drained(sent + ms(99), true), None);
            assert_eq!(input.last_idle, sent);
            assert_eq!(input.last, checked - ms(100));
        }
    }

    #[test]
    fn loopback_drains_separate_packets_across_pause_and_stop_into_the_saved_wave() {
        use std::fs;

        // Use the real recording worker and embedded models, with only
        // the WASAPI calls replaced. Never open a device or a user project.
        let now = || qpc_now().unwrap();
        let dir = std::env::temp_dir().join(format!(
            "dicktator-packets-{}-{}",
            std::process::id(),
            now()
        ));
        fs::create_dir(&dir).unwrap();
        let config = Config {
            mode: Mode::Record,
            tracks: vec![Track {
                name: "Loopback".into(),
                language: "en".into(),
            }],
            initial_gain: vec![100],
            translate: false,
            input: None,
            audio_track: None,
            fallback_language: None,
            output: Some(dir.clone()),
            text: String::new(),
        };
        let stop = Arc::new(OnceLock::new());
        let ms = Duration::from_millis;
        let mut input = Input::new(0, 48_000, 2, QueueClock::new(Some(9_600), 48_000));
        let studio = Studio::start_with_input_clock(
            config,
            recognition::assets().unwrap(),
            Instant::now() - ms(30),
            Some(stop.clone()),
        )
        .unwrap();
        assert!(studio.feed(0, 48_000, 2, &[]));
        let watch = Watch::new();
        let mut pcm = Vec::new();
        let mut first = true;
        let initial_idle = input.last_idle;
        assert!(
            input
                .drain(&studio, &watch, &mut pcm, false, &stop, |pcm| {
                    if std::mem::take(&mut first) {
                        pcm.resize(960, 0.125);
                        Ok(Packet::Untimed(Instant::now()))
                    } else {
                        Ok(Packet::Empty)
                    }
                })
                .unwrap()
        );

        let before = now();
        thread::sleep(ms(50));
        studio.pause(true);
        let private = now();
        thread::sleep(ms(30));
        studio.pause(false);
        let resumed = now();
        thread::sleep(ms(40));
        let end = Instant::now();
        let tail = now() - 50_000; // 5 ms of the last 10 ms packet precede Stop.
        stop.set(end).unwrap();
        thread::sleep(ms(20));
        // All of these arrive in ONE drain. Concatenating them under
        // 'before' would save the entire private packet before the pause.
        let mut packets = [
            (Some(before), 0.25, end),
            (Some(private), 0.875, end),
            (None, 0.75, end),            // unsafe age after Resume
            (Some(before), 0.625, end),   // repeated stale QPC
            (None, 0.75, Instant::now()), // no frames certifiably before Stop
            (Some(resumed), 0.375, end),
            (Some(tail), 0.5, end),
            (Some(now()), 0.875, end), // wholly after Stop
        ]
        .into_iter();
        assert!(
            input
                .drain(&studio, &watch, &mut pcm, true, &stop, |pcm| {
                    let Some((stamp, value, stopped)) = packets.next() else {
                        return Ok(Packet::Empty);
                    };
                    let kept = frames_until(480, 48_000, stamp, stop.get().copied(), Some(stopped));
                    if kept == 0 {
                        return Ok(Packet::Skipped);
                    }
                    pcm.resize(kept * 2, value);
                    Ok(stamp.map_or(Packet::Untimed(stopped), Packet::Timed))
                })
                .unwrap()
        );
        assert_eq!(packets.len(), 0);
        assert_eq!(input.last_idle, initial_idle);
        studio.stop();
        let deadline = Instant::now() + Duration::from_secs(30);
        while !studio.snapshot().done {
            assert!(Instant::now() < deadline);
            thread::sleep(ms(10));
        }
        let snapshot = studio.snapshot();
        assert_eq!(snapshot.error, "");
        let wav = fs::read(snapshot.folder.unwrap().join("track-01.wav")).unwrap();
        fs::remove_dir_all(dir).unwrap();
        let data = wav.windows(4).position(|id| id == b"data").unwrap() + 8;
        let samples = wav[data..].as_chunks::<2>().0;
        let count = |v: i16| {
            samples
                .iter()
                .filter(|&&b| i16::from_le_bytes(b) == v)
                .count()
        };
        for kept in [4_096, 8_192, 12_288] {
            assert!((958..=962).contains(&count(kept)), "missing marker {kept}");
        }
        assert!((400..=482).contains(&count(16_384)));
        for rejected in [20_480, 24_576, 28_672] {
            assert_eq!(count(rejected), 0, "leaked marker {rejected}");
        }
    }

    #[test]
    fn cancelling_connect_does_not_wait_for_or_rearm_a_late_driver() {
        let (mut session, ready) = Session::pending();
        let watch = Arc::new(Watch::new());
        session.driver = Some(watch.clone());
        assert!(matches!(session.poll(), Ok(None)));
        session.stop(true);
        let first = session.stop.get().copied().unwrap();
        session.stop(true);
        assert_eq!(session.stop.get(), Some(&first));
        assert!(matches!(session.poll(), Err(error) if error == cancelled_error()));
        assert!(!watch.opening());
        assert_eq!(watch.progress(), Err(cancelled_error()));
        assert!(ready.send(Err("late driver")).is_err());
    }

    #[test]
    fn stop_after_client_start_keeps_the_project_receiver_until_delivery() {
        let (mut session, ready) = Session::pending();
        let watch = Arc::new(Watch::new());
        session.driver = Some(watch.clone());
        watch.progress().unwrap();
        session.stop(true);
        assert!(matches!(session.poll(), Ok(None)));
        assert!(ready.send(Err("project result")).is_ok());
        assert!(matches!(session.poll(), Err("project result")));
    }

    #[test]
    fn loopback_starts_before_mic_without_shifting_tracks_or_the_first_timestamp() {
        let sources = [Source::Mic("usb".into()), Source::Speakers];
        let mut prepared = Vec::new();
        let mut started = Vec::new();
        let (origin, tracks) = start_inputs(
            &sources,
            &|| true,
            |source| {
                prepared.push(source.clone());
                Ok(source.clone())
            },
            |client| {
                started.push((client.clone(), Instant::now()));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(prepared, [sources[1].clone(), sources[0].clone()]);
        assert_eq!(started[0].0, Source::Speakers);
        assert_eq!(started[1].0, sources[0]);
        assert!(origin <= started[0].1);
        assert_eq!(tracks, sources);
    }

    #[test]
    fn failed_or_cancelled_start_drops_every_input_before_retry() {
        use std::rc::Rc;

        let sources = [Source::Mic("usb".into()), Source::Speakers];
        for cancel in [false, true] {
            let stop = AtomicBool::new(false);
            let opened = Rc::new(());
            let mut attempts = 0;
            let result = start_inputs(
                &sources,
                &|| !stop.load(Ordering::Acquire),
                |_| Ok(None),
                |slot| {
                    attempts += 1;
                    if attempts == 2 {
                        stop.store(cancel, Ordering::Release);
                        return Err(lost_error());
                    }
                    *slot = Some(opened.clone());
                    Ok(())
                },
            );
            assert_eq!(attempts, 2);
            assert_eq!(Rc::strong_count(&opened), 1);
            assert_eq!(
                result,
                Err(if cancel {
                    cancelled_error()
                } else {
                    lost_error()
                })
            );
        }
        let stop = AtomicBool::new(true);
        assert_eq!(
            start_inputs(
                &sources,
                &|| !stop.load(Ordering::Acquire),
                |_| Ok(()),
                |_| panic!("input started after stop")
            ),
            Err(cancelled_error())
        );
        stop.store(false, Ordering::Release);
        assert_eq!(
            start_inputs(
                &sources,
                &|| !stop.load(Ordering::Acquire),
                |_| Ok(()),
                |_| {
                    stop.store(true, Ordering::Release);
                    Ok(())
                }
            ),
            Err(cancelled_error())
        );
    }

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
        config.initial_gain.push(201);
        assert!(validate(&config, std::slice::from_ref(&microphone)).is_err());
        config.initial_gain.clear();
        config.tracks.push(track);
        assert!(validate(&config, &[microphone.clone(), microphone.clone()]).is_err());
        assert!(validate(&config, &[microphone, Source::Speakers]).is_ok());
    }
}

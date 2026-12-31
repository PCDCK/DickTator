//! Local playback through the shared-mode render endpoint. Only the worker
//! owns COM objects. A new seek drops the previous job before taking output.
use super::{Com, audio::enumerator};
use crate::interface::tr;
use dicktator_core::studio::{Playback, Studio};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{Media::Audio::*, System::Com::CLSCTX_ALL};

type Result<T> = std::result::Result<T, &'static str>;
fn output_error() -> &'static str {
    tr(
        "Звук недоступен. Проверь устройство вывода.",
        "Audio unavailable. Check your output device.",
    )
}
static SPEAKERS: Mutex<()> = Mutex::new(());

pub struct Player {
    pub stop: Arc<AtomicBool>,
    position: Arc<AtomicU64>,
    done: mpsc::Receiver<Result<()>>,
}

impl Player {
    pub fn start(studio: Arc<Studio>, offset: u64, track: Option<usize>) -> Result<Self> {
        let (tx, done) = mpsc::channel();
        let position = Arc::new(AtomicU64::new(offset));
        let progress = position.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        thread::Builder::new()
            .name("studio-play".into())
            .spawn(move || {
                if flag.load(Ordering::Acquire) {
                    return;
                }
                let result = studio.playback(offset, track).and_then(|source| {
                    let _guard = SPEAKERS.lock().unwrap_or_else(|e| e.into_inner());
                    if flag.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    render(source, offset, &progress, &flag)
                });
                let _ = tx.send(result);
            })
            .map_err(|_| output_error())?;
        Ok(Self {
            stop,
            position,
            done,
        })
    }

    pub fn position(&self) -> u64 {
        self.position.load(Ordering::Relaxed)
    }

    pub fn finished(&self) -> Option<Result<()>> {
        match self.done.try_recv() {
            Ok(value) => Some(value),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(output_error())),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn render(
    mut source: Playback,
    offset: u64,
    progress: &AtomicU64,
    stop: &AtomicBool,
) -> Result<()> {
    let _com = Com::worker().map_err(|_| output_error())?;
    // The shared engine converts to the endpoint's native format. No
    // exclusive access, volume writes or device reconfiguration.
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: Playback::CHANNELS as u16,
        nSamplesPerSec: Playback::RATE,
        nAvgBytesPerSec: Playback::RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    unsafe {
        let device = enumerator()
            .and_then(|d| d.GetDefaultAudioEndpoint(eRender, eConsole))
            .map_err(|_| output_error())?;
        let client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|_| output_error())?;
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                1_000_000,
                0,
                &format,
                None,
            )
            .map_err(|_| output_error())?;
        let sink: IAudioRenderClient = client.GetService().map_err(|_| output_error())?;
        let capacity = client.GetBufferSize().map_err(|_| output_error())?;
        if capacity == 0 {
            return Err(output_error());
        }
        let mut frames = 0u64;
        let mut eof = false;
        let mut audio = vec![0.; capacity.min(8192) as usize * Playback::CHANNELS];
        let mut last = Instant::now();
        let mut previous = 0;
        while !stop.load(Ordering::Acquire) {
            let buffered = client.GetCurrentPadding().map_err(|_| output_error())?;
            let played = frames.saturating_sub(u64::from(buffered));
            if played != previous {
                progress.store(
                    offset + played * 1000 / u64::from(Playback::RATE),
                    Ordering::Relaxed,
                );
                previous = played;
                last = Instant::now();
            } else if last.elapsed() >= Duration::from_secs(5) {
                return Err(output_error());
            }
            if eof && buffered == 0 {
                break;
            }
            let free = capacity.saturating_sub(buffered).min(8192) as usize;
            if !eof && free > 0 {
                let n = source.read(&mut audio[..free * Playback::CHANNELS])?;
                if stop.load(Ordering::Acquire) {
                    break;
                }
                if n == 0 {
                    eof = true;
                    continue;
                }
                let raw = sink
                    .GetBuffer(n as u32)
                    .map_err(|_| output_error())?
                    .cast::<i16>();
                for (i, value) in audio[..n * Playback::CHANNELS].iter().enumerate() {
                    raw.add(i).write_unaligned((value * 32768.).round() as i16);
                }
                sink.ReleaseBuffer(n as u32, 0)
                    .map_err(|_| output_error())?;
                if frames == 0 {
                    client.Start().map_err(|_| output_error())?;
                }
                frames += n as u64;
            }
            thread::sleep(Duration::from_millis(8));
        }
        if frames > 0 {
            client.Stop().map_err(|_| output_error())?;
        }
    }
    Ok(())
}

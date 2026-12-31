//! WASAPI shared capture. Studio and hold-to-dictate own independent, short-lived clients.
use super::Com;
use std::{ptr, slice, sync::OnceLock, time::Duration};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::E_FAIL,
        Media::{Audio::*, Multimedia::WAVE_FORMAT_IEEE_FLOAT},
        System::Com::{
            CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ,
            StructuredStorage::PropVariantToStringAlloc,
        },
    },
    core::{HSTRING, PWSTR, Result},
};
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

#[derive(Clone, Eq, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

// GetBuffer reports the first frame in 100 ns units, unlike the raw ticks
// returned by QueryPerformanceCounter. Do the scaling in integer arithmetic.
fn packet_age(first: u64) -> Option<Duration> {
    static FREQUENCY: OnceLock<u64> = OnceLock::new();
    let hz = *FREQUENCY.get_or_init(|| {
        let mut hz = 0;
        unsafe {
            QueryPerformanceFrequency(&mut hz);
        }
        hz.max(0) as u64
    });
    let mut now = 0;
    if first == 0 || hz == 0 || unsafe { QueryPerformanceCounter(&mut now) } == 0 {
        return None;
    }
    let now = u128::from(u64::try_from(now).ok()?) * 10_000_000 / u128::from(hz);
    let delay = u64::try_from(now).ok()?.checked_sub(first)?;
    Some(Duration::from_nanos(delay.checked_mul(100)?))
}

pub(super) fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

// GetId and PropVariantToStringAlloc both return COM task allocations.
unsafe fn take_string(value: PWSTR) -> String {
    unsafe {
        let text = value.to_string().unwrap_or_default();
        CoTaskMemFree(Some(value.0.cast()));
        text
    }
}

fn describe(device: IMMDevice) -> Result<Device> {
    unsafe {
        let id = take_string(device.GetId()?);
        let store = device.OpenPropertyStore(STGM_READ)?;
        let prop = store.GetValue(&PKEY_Device_FriendlyName)?;
        let name = PropVariantToStringAlloc(&prop)?;
        Ok(Device {
            id,
            name: take_string(name),
        })
    }
}

pub fn devices() -> Result<Vec<Device>> {
    unsafe {
        let endpoints = enumerator()?.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        Ok((0..endpoints.GetCount()?)
            .filter_map(|i| endpoints.Item(i).and_then(describe).ok())
            .filter(|d| !d.id.is_empty() && !d.name.is_empty())
            .collect())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Source {
    Mic(String),
    Speakers,
    Application(super::loopback::Application),
}

pub struct Capture {
    reader: IAudioCaptureClient,
    client: IAudioClient,
    process: Option<super::process::Process>,
    pub rate: u32,
    pub channels: usize,
    received: bool,
    loopback: bool,
    started: bool,
    _com: Com,
}

// Ask a two-channel endpoint for both channels. Letting the OS make mono
// here can suppress an inverted copy of the voice before the speech mixer.
// Keep the previous mono request for other layouts or an unknown format.
fn microphone_channels(client: &IAudioClient) -> usize {
    unsafe {
        let Ok(format) = client.GetMixFormat() else {
            return 1;
        };
        if format.is_null() {
            return 1;
        }
        let channels = (*format).nChannels;
        CoTaskMemFree(Some(format.cast()));
        if channels == 2 { 2 } else { 1 }
    }
}

impl Capture {
    pub fn is_microphone(&self) -> bool {
        !self.loopback
    }

    pub fn open(id: &str) -> Result<Self> {
        let mut input = Self::prepare(&Source::Mic(id.into()), true)?;
        input.start()?;
        Ok(input)
    }

    pub fn prepare(source: &Source, dictation: bool) -> Result<Self> {
        let com = Com::worker()?;
        let loopback = !matches!(source, Source::Mic(_));
        let mut process = None;
        unsafe {
            let client: IAudioClient = match source {
                Source::Mic(id) => {
                    let devices = enumerator()?;
                    let device = if id.is_empty() {
                        devices.GetDefaultAudioEndpoint(eCapture, eConsole)?
                    } else {
                        devices.GetDevice(&HSTRING::from(id))?
                    };
                    device.Activate(CLSCTX_ALL, None)?
                }
                Source::Speakers => enumerator()?
                    .GetDefaultAudioEndpoint(eRender, eConsole)?
                    .Activate(CLSCTX_ALL, None)?,
                Source::Application(app) => {
                    let (client, owner) = app.open()?;
                    process = Some(owner);
                    client
                }
            };
            let channels = if loopback {
                2
            } else {
                microphone_channels(&client)
            };
            let rate = if dictation {
                dicktator_core::SAMPLE_RATE
            } else {
                48000
            };
            // Keep the floating-point output mix in f32 through software
            // gain, resampling and the meters. Quantize only at the WAV writer.
            let bytes = if loopback { 4 } else { 2 };
            let format = WAVEFORMATEX {
                wFormatTag: if loopback {
                    WAVE_FORMAT_IEEE_FLOAT
                } else {
                    WAVE_FORMAT_PCM
                } as u16,
                nChannels: channels as u16,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * (channels * bytes) as u32,
                nBlockAlign: (channels * bytes) as u16,
                wBitsPerSample: (bytes * 8) as u16,
                cbSize: 0,
            };
            let mut flags =
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            if loopback {
                flags |= AUDCLNT_STREAMFLAGS_LOOPBACK;
            }
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                2_000_000, // 200 ms in 100 ns units
                0,
                &format,
                None,
            )?;
            let reader = client.GetService()?;
            Ok(Self {
                reader,
                client,
                process,
                rate,
                channels,
                received: false,
                loopback,
                started: false,
                _com: com,
            })
        }
    }

    pub fn start(&mut self) -> Result<()> {
        unsafe { self.client.Start()? }
        self.started = true;
        Ok(())
    }

    pub fn stop(&mut self) -> Result<()> {
        if self.started {
            unsafe { self.client.Stop()? }
            self.started = false;
        }
        Ok(())
    }

    pub fn read(&mut self, buffer: &mut Vec<f32>) -> Result<()> {
        self.read_timed(buffer).map(|_| ())
    }

    pub fn read_timed(&mut self, buffer: &mut Vec<f32>) -> Result<Option<Duration>> {
        let mut first = None;
        if self.process.as_ref().is_some_and(|p| !p.alive()) {
            return Err(E_FAIL.into());
        }
        unsafe {
            while self.reader.GetNextPacketSize()? != 0 {
                let mut data = ptr::null_mut();
                let (mut frames, mut flags, mut timestamp) = (0, 0, 0);
                self.reader.GetBuffer(
                    &mut data,
                    &mut frames,
                    &mut flags,
                    None,
                    Some(&mut timestamp),
                )?;
                if frames == 0 {
                    break;
                }
                let samples = frames as usize * self.channels;
                if buffer.is_empty() && flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0 {
                    first = Some(timestamp);
                }
                // Loopback may have no packets while the selected app is
                // silent. The writer aligns these intervals to the same clock.
                let gap = !self.loopback
                    && self.received
                    && flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                if gap || (!silent && data.is_null()) {
                    self.reader.ReleaseBuffer(frames)?;
                    return Err(E_FAIL.into());
                }
                if silent {
                    buffer.resize(buffer.len() + samples, 0.0);
                } else if self.loopback {
                    let bytes = slice::from_raw_parts(data, samples * 4);
                    buffer.extend(
                        bytes
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|v| f32::from_le_bytes(*v)),
                    );
                } else {
                    // Exactly one little-endian i16 per channel per frame.
                    let bytes = slice::from_raw_parts(data, samples * 2);
                    buffer.extend(
                        bytes
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|v| i16::from_le_bytes(*v) as f32 / 32768.0),
                    );
                }
                self.reader.ReleaseBuffer(frames)?;
                self.received = true;
                if buffer.len() >= 32_768 {
                    break;
                }
            }
            Ok(first.and_then(packet_age))
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread::sleep, time::Duration};

    #[test]
    #[ignore = "requires a configured test audio source"]
    fn shared_capture() {
        let _com = Com::worker().unwrap();
        let devices = devices().unwrap();
        assert!(!devices.is_empty());
        for id in ["", &devices[0].id] {
            let mut capture = Capture::open(id).unwrap();
            let mut buffer = vec![];
            for _ in 0..30 {
                sleep(Duration::from_millis(10));
                capture.read(&mut buffer).unwrap();
            }
            capture.stop().unwrap();
            capture.read(&mut buffer).unwrap();
            assert!(buffer.len() > 2400, "got {} samples", buffer.len());
            assert!(buffer.iter().all(|v| v.abs() <= 1.0));
        }
    }
}

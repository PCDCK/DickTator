//! WASAPI shared capture. Studio and hold-to-dictate own independent, short-lived clients.
use super::Com;
use std::{ptr, slice};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::E_FAIL,
        Media::Audio::*,
        System::Com::{
            CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ,
            StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
        },
    },
    core::{HSTRING, PWSTR, Result},
};

pub struct Device {
    pub id: String,
    pub name: String,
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
        let mut prop = store.GetValue(&PKEY_Device_FriendlyName)?;
        let name = PropVariantToStringAlloc(&prop);
        let _ = PropVariantClear(&mut prop);
        Ok(Device {
            id,
            name: take_string(name?),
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
    process: Option<super::loopback::Process>,
    pub rate: u32,
    pub channels: usize,
    received: bool,
    loopback: bool,
    started: bool,
    _com: Com,
}

impl Capture {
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
            let channels = if loopback { 2 } else { 1 };
            let rate = if dictation {
                dicktator_core::SAMPLE_RATE
            } else {
                48000
            };
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: channels as u16,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * (channels as u32 * 2),
                nBlockAlign: (channels * 2) as u16,
                wBitsPerSample: 16,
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
        if self.process.as_ref().is_some_and(|p| !p.alive()) {
            return Err(E_FAIL.into());
        }
        unsafe {
            while self.reader.GetNextPacketSize()? != 0 {
                let mut data = ptr::null_mut();
                let (mut frames, mut flags) = (0, 0);
                self.reader
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if frames == 0 {
                    break;
                }
                let samples = frames as usize * self.channels;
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
            Ok(())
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

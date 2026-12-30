//! WASAPI shared capture. A device is opened only for the duration of a gesture.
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

fn enumerator() -> Result<IMMDeviceEnumerator> {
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

pub struct Capture {
    reader: IAudioCaptureClient,
    client: IAudioClient,
    received: bool,
    _com: Com,
}

impl Capture {
    pub fn open(id: &str) -> Result<Self> {
        let com = Com::worker()?;
        unsafe {
            let devices = enumerator()?;
            let device = if id.is_empty() {
                devices.GetDefaultAudioEndpoint(eCapture, eConsole)?
            } else {
                // Do not silently record from another mic when the chosen one is gone.
                devices.GetDevice(&HSTRING::from(id))?
            };
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: 1,
                nSamplesPerSec: dicktator_core::SAMPLE_RATE,
                nAvgBytesPerSec: dicktator_core::SAMPLE_RATE * 2,
                nBlockAlign: 2,
                wBitsPerSample: 16,
                cbSize: 0,
            };
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                2_000_000, // 200 ms in 100 ns units
                0,
                &format,
                None,
            )?;
            let reader = client.GetService()?;
            client.Start()?;
            Ok(Self {
                reader,
                client,
                received: false,
                _com: com,
            })
        }
    }

    pub fn stop(&self) -> Result<()> {
        unsafe { self.client.Stop() }
    }

    pub fn read(&mut self, buffer: &mut Vec<f32>) -> Result<()> {
        unsafe {
            while self.reader.GetNextPacketSize()? != 0 {
                let mut data = ptr::null_mut();
                let (mut frames, mut flags) = (0, 0);
                self.reader
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if frames == 0 {
                    break;
                }
                // The first packet can legitimately carry the discontinuity flag.
                let gap =
                    self.received && flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0 as u32 != 0;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                if gap || (!silent && data.is_null()) {
                    self.reader.ReleaseBuffer(frames)?;
                    return Err(E_FAIL.into());
                }
                if silent {
                    buffer.resize(buffer.len() + frames as usize, 0.0);
                } else {
                    // The requested format guarantees two bytes per frame. No
                    // borrowed packet data survives the matching ReleaseBuffer.
                    let bytes = slice::from_raw_parts(data, frames as usize * 2);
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
            }
            Ok(())
        }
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

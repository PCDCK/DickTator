//! WASAPI output sessions. Only the explicitly selected process tree or
//! explicitly selected system endpoint may be activated. Keep a handle to the
//! original process to detect exits and reject reuse of a numeric PID.
use super::audio::enumerator;
use std::{
    collections::BTreeMap,
    mem::ManuallyDrop,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    sync::mpsc::{self, SyncSender},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, E_OUTOFMEMORY, S_OK},
        Media::Audio::*,
        System::{
            Com::{
                BLOB, CLSCTX_ALL, CoTaskMemAlloc,
                StructuredStorage::{
                    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
                },
            },
            Variant::VT_BLOB,
        },
    },
    core::{Interface, Ref, Result, implement},
};
use windows_sys::Win32::{
    Foundation::{FILETIME, WAIT_TIMEOUT},
    System::{SystemInformation::*, Threading::*},
};

pub fn supported() -> bool {
    // The manifest declares support for Windows 10 and later.
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    unsafe { GetVersionExW(&mut version) != 0 && version.dwBuildNumber >= 20348 }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Application {
    pid: u32,
    created: u64,
    pub name: String,
}

pub struct Process(OwnedHandle);
impl Process {
    fn open(pid: u32) -> Option<Self> {
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        let handle = unsafe { OpenProcess(access, 0, pid) };
        if handle.is_null() {
            return None;
        }
        Some(Self(unsafe { OwnedHandle::from_raw_handle(handle) }))
    }

    fn creation_time(&self) -> Option<u64> {
        let mut start = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if unsafe {
            GetProcessTimes(
                self.0.as_raw_handle(),
                &mut start,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        } == 0
        {
            return None;
        }
        Some((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
    }

    fn name(&self) -> Option<String> {
        let mut buffer = vec![0u16; 32768];
        let mut len = buffer.len() as u32;
        if unsafe {
            QueryFullProcessImageNameW(
                self.0.as_raw_handle(),
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &mut len,
            )
        } == 0
        {
            return None;
        }
        let file = String::from_utf16_lossy(&buffer[..len as usize]);
        Some(Path::new(&file).file_stem()?.to_string_lossy().into_owned())
    }

    pub fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }
}

impl Application {
    fn describe(pid: u32) -> Option<Self> {
        let process = Process::open(pid)?;
        Some(Self {
            pid,
            created: process.creation_time()?,
            name: format!("{} · {pid}", process.name()?),
        })
    }

    pub fn open(&self) -> Result<(IAudioClient, Process)> {
        let process = Process::open(self.pid).ok_or(E_FAIL)?;
        if process.creation_time() != Some(self.created) || !process.alive() {
            return Err(E_FAIL.into());
        }
        let client = activate(self.pid)?;
        if !process.alive() {
            return Err(E_FAIL.into());
        }
        Ok((client, process))
    }
}

// Browser audio may belong to a utility process, even though the user
// wants the browser's own process tree. Include visible app roots as explicit
// choices. Do not read window titles, paths beyond the image name or content.
fn visible_apps() -> Vec<u32> {
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::*,
    };
    unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(window) != 0
                && GetWindow(window, GW_OWNER).is_null()
                && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
                && GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION
            {
                let mut pid = 0;
                GetWindowThreadProcessId(window, &mut pid);
                if pid != 0 && pid != std::process::id() {
                    (*(data as *mut Vec<u32>)).push(pid);
                }
            }
        }
        1
    }
    let mut result: Vec<u32> = Vec::new();
    unsafe {
        EnumWindows(Some(collect), (&raw mut result) as isize);
    }
    result.sort_unstable();
    result.dedup();
    result
}

pub fn applications() -> Result<Vec<Application>> {
    if !supported() {
        return Ok(vec![]);
    }
    let mut found = BTreeMap::new();
    unsafe {
        let endpoints = enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for n in 0..endpoints.GetCount()? {
            let Ok(manager) = endpoints
                .Item(n)
                .and_then(|e| e.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
            else {
                continue;
            };
            let Ok(sessions) = manager.GetSessionEnumerator() else {
                continue;
            };
            for i in 0..sessions.GetCount()? {
                let Ok(control) = sessions
                    .GetSession(i)
                    .and_then(|c| c.cast::<IAudioSessionControl2>())
                else {
                    continue;
                };
                if control.IsSystemSoundsSession() == S_OK
                    || control.GetState().ok() == Some(AudioSessionStateExpired)
                {
                    continue;
                }
                if let Ok(pid) = control.GetProcessId()
                    && let Some(app) = Application::describe(pid)
                {
                    found.insert(pid, app);
                }
            }
        }
    }
    let mut open = Vec::new();
    for pid in visible_apps() {
        if !found.contains_key(&pid)
            && let Some(app) = Application::describe(pid)
        {
            open.push(app);
        }
    }
    let mut result: Vec<_> = found.into_values().collect();
    result.sort_by_cached_key(|app| app.name.to_lowercase());
    open.sort_by_cached_key(|app| app.name.to_lowercase());
    result.extend(open);
    Ok(result)
}

// Only signal completion from the system callback. The client and all other
// WASAPI interfaces stay in the MTA of the capture worker.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completion(SyncSender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.try_send(());
        Ok(())
    }
}

fn parameters(pid: u32) -> AUDIOCLIENT_ACTIVATION_PARAMS {
    AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    }
}

fn activation_blob(pid: u32) -> Result<PROPVARIANT> {
    // windows-rs drops PROPVARIANT via PropVariantClear, which frees a VT_BLOB
    // with the COM task allocator. Give it ownership even on activation errors.
    let size = size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>();
    let request = unsafe { CoTaskMemAlloc(size) }.cast::<AUDIOCLIENT_ACTIVATION_PARAMS>();
    if request.is_null() {
        return Err(E_OUTOFMEMORY.into());
    }
    unsafe { request.write(parameters(pid)) };
    Ok(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size as u32,
                        pBlobData: request.cast(),
                    },
                },
                ..Default::default()
            }),
        },
    })
}

fn activate(pid: u32) -> Result<IAudioClient> {
    if pid == 0 || !supported() {
        return Err(E_FAIL.into());
    }
    let variant = activation_blob(pid)?;
    let (notify, pending) = mpsc::sync_channel(1);
    let done: IActivateAudioInterfaceCompletionHandler = Completion(notify).into();
    unsafe {
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&variant),
            &done,
        )?;
        pending
            .recv_timeout(Duration::from_secs(8))
            .map_err(|_| E_FAIL)?;
        let mut status = E_FAIL;
        let mut object = None;
        operation.GetActivateResult(&mut status, &mut object)?;
        status.ok()?;
        object.ok_or(E_FAIL)?.cast()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_parameters_survive_repeated_variant_cleanup() {
        let _com = super::super::Com::worker().unwrap();
        for pid in 1..=128 {
            let value = activation_blob(pid).unwrap();
            let variant = unsafe { &*value.Anonymous.Anonymous };
            assert_eq!(variant.vt, VT_BLOB);
            let blob = unsafe { variant.Anonymous.blob };
            assert_eq!(
                blob.cbSize as usize,
                size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>()
            );
            assert!(!blob.pBlobData.is_null());
            let request = unsafe { &*blob.pBlobData.cast::<AUDIOCLIENT_ACTIVATION_PARAMS>() };
            let options = unsafe { request.Anonymous.ProcessLoopbackParams };
            assert_eq!(options.TargetProcessId, pid);
            drop(value);
        }
    }

    #[test]
    fn loopback_only_includes_the_requested_process() {
        let request = parameters(712);
        assert_eq!(
            request.ActivationType,
            AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK
        );
        let options = unsafe { request.Anonymous.ProcessLoopbackParams };
        assert_eq!(options.TargetProcessId, 712);
        assert_eq!(
            options.ProcessLoopbackMode,
            PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
        );
        assert!(activate(0).is_err());
        assert!(Process::open(0).is_none());
        assert!(Process::open(std::process::id()).is_none());
    }

    #[test]
    fn missing_source_never_degrades_to_whole_device() {
        let app = Application {
            pid: 0,
            created: 0,
            name: "No longer running".into(),
        };
        assert!(app.open().is_err());
    }
}

#[cfg(test)]
mod check;

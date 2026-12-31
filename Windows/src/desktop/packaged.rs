//! Exercise the actual release app in a disposable Windows test profile.
//! Only address controls owned by the process we just launched. Never open
//! a capture device, simulate global hotkeys or touch the clipboard.
use super::{layout::*, ui::QUIT, wide};
use std::{
    path::PathBuf,
    process::{Child, Command},
    ptr, thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{Input::KeyboardAndMouse::IsWindowEnabled, WindowsAndMessaging::*},
};

struct Instance(Child);

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait(description: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(
            Instant::now() < deadline,
            "Timed out waiting for {description}"
        );
        thread::sleep(Duration::from_millis(40));
    }
}

fn owner(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, &mut pid) };
    pid
}

struct Window {
    pid: u32,
    handle: HWND,
}
impl Window {
    unsafe extern "system" fn find(window: HWND, data: isize) -> i32 {
        // EnumWindows is synchronous and borrows this single local Window.
        let instance = unsafe { &mut *(data as *mut Self) };
        if owner(window) == instance.pid
            && unsafe { IsWindowVisible(window) != 0 && !GetDlgItem(window, TITLE).is_null() }
        {
            instance.handle = window;
            return 0;
        }
        1
    }

    fn open(app: &mut Child) -> Self {
        let mut window = Self {
            pid: app.id(),
            handle: ptr::null_mut(),
        };
        wait("the main dialog of the extracted app", || {
            assert!(
                app.try_wait().unwrap().is_none(),
                "Application exited during startup"
            );
            unsafe { EnumWindows(Some(Self::find), (&raw mut window) as isize) };
            !window.handle.is_null()
        });
        let mut caption = [0u16; 32];
        let n =
            unsafe { GetWindowTextW(window.handle, caption.as_mut_ptr(), caption.len() as i32) };
        assert_eq!(
            String::from_utf16_lossy(&caption[..n as usize]),
            "DickTator"
        );
        window
    }

    fn child(&self, id: i32) -> HWND {
        let handle = unsafe { GetDlgItem(self.handle, id) };
        assert_eq!(owner(handle), self.pid, "Missing control {id}");
        handle
    }
    fn send(&self, id: i32, message: u32, w: usize, l: isize) -> usize {
        let mut result = 0;
        let ok = unsafe {
            SendMessageTimeoutW(
                self.child(id),
                message,
                w,
                l,
                SMTO_ABORTIFHUNG,
                5000,
                &mut result,
            )
        };
        assert_ne!(ok, 0, "Unresponsive control {id}");
        result
    }
    fn text(&self, id: i32) -> String {
        let mut buffer = [0u16; 1024];
        let n = self.send(id, WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize);
        String::from_utf16_lossy(&buffer[..n])
    }
    fn click(&self, id: i32) {
        let h = self.child(id);
        wait("an enabled button", || unsafe {
            IsWindowVisible(h) != 0 && IsWindowEnabled(h) != 0
        });
        self.send(id, BM_CLICK, 0, 0);
    }
    fn translate(&self, input: &str, expected: &str) {
        let value = wide(input);
        assert_ne!(self.send(TYPED, WM_SETTEXT, 0, value.as_ptr() as isize), 0);
        self.click(PROCESS);
        wait("offline translation", || {
            self.text(RESULT).to_lowercase().contains(expected)
                && unsafe { IsWindowEnabled(self.child(TYPED)) != 0 }
        });
        assert_eq!(self.text(MESSAGE), "");
    }
}

#[test]
#[ignore = "run from Windows CI with DICKTATOR_TEST_APP pointing at the extracted EXE"]
fn packaged_ui() {
    let app = PathBuf::from(std::env::var_os("DICKTATOR_TEST_APP").expect("Extract the ZIP first"));
    assert!(app.is_absolute() && app.file_name().unwrap() == "DickTator.exe");
    let mut child = Instance(Command::new(app).spawn().unwrap());
    let ui = Window::open(&mut child.0);
    for (page, title) in [
        (RECORD, "Запись"),
        (LIVE, "Субтитры"),
        (FILE, "Файлы"),
        (DICTATION, "Диктовка"),
        (TEXT, "Перевод"),
    ] {
        ui.click(page);
        wait(title, || ui.text(TITLE) == title);
    }
    if ui.text(SWAP).starts_with("С английского") {
        ui.click(SWAP);
        wait("Russian source", || ui.text(SWAP).starts_with("С русского"));
    }
    ui.translate("Сегодня хорошая погода.", "weather");
    ui.click(SWAP);
    wait("reusing the translation", || {
        ui.text(TYPED).to_lowercase().contains("weather")
    });
    ui.translate("The weather is nice today.", "погод");
    ui.click(CLEAR_TYPED);
    wait("clearing both fields", || {
        ui.text(RESULT).is_empty() && ui.text(TYPED).is_empty()
    });
    ui.click(SWAP);
    ui.click(QUIT);
    wait("clean exit", || child.0.try_wait().unwrap().is_some());
    assert!(child.0.wait().unwrap().success());
    println!("Extracted app: all five pages, RU → EN, swap, EN → RU, clear and exit OK");
}

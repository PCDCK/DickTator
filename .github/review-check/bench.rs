// QA copy only. A frozen mock transcript allows two builds to see identical
// status, language and draft changes at the same audio batch boundaries.
use std::{
    io::Write,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    UI::WindowsAndMessaging::*,
};
pub static HELD: AtomicBool = AtomicBool::new(false);
const CANDIDATE: bool = /*VARIANT*/ false;
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::FILETIME, System::Threading::*};
static POST: Mutex<VecDeque<(u8, Instant)>> = Mutex::new(VecDeque::new());
static SAMPLES: Mutex<Vec<(u8, u128)>> = Mutex::new(vec![]);
static START: Mutex<Option<(Instant, u64, u64)>> = Mutex::new(None);
static TICKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn cpu(main: bool) -> u64 {
    let mut times = [FILETIME::default(); 4];
    let p = times.as_mut_ptr();
    let ok = unsafe {
        let (call, handle) = if main {
            (
                GetThreadTimes as unsafe extern "system" fn(_, _, _, _, _) -> _,
                GetCurrentThread(),
            )
        } else {
            (
                GetProcessTimes as unsafe extern "system" fn(_, _, _, _, _) -> _,
                GetCurrentProcess(),
            )
        };
        call(handle, p, p.add(1), p.add(2), p.add(3))
    };
    assert_ne!(ok, 0);
    times[2..]
        .iter()
        .map(|x| ((x.dwHighDateTime as u64) << 32) | x.dwLowDateTime as u64)
        .sum::<u64>()
        / 10
}
pub fn begin() {
    HELD.store(true, Ordering::Release);
    POST.lock().unwrap().clear();
    SAMPLES.lock().unwrap().clear();
    TICKS.store(0, std::sync::atomic::Ordering::Relaxed);
    *START.lock().unwrap() = Some((Instant::now(), cpu(true), cpu(false)));
}
pub fn check() {
    TICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}
pub fn post(stage: u8) {
    POST.lock().unwrap().push_back((stage, Instant::now()));
}
pub fn receive(stage: u8) {
    let mut q = POST.lock().unwrap();
    let i = q.iter().position(|(s, _)| *s == stage).unwrap();
    let posted = q.remove(i).unwrap().1;
    SAMPLES
        .lock()
        .unwrap()
        .push((stage, posted.elapsed().as_micros()));
}
pub fn finish(panel: HWND) {
    let (from, u, p) = START.lock().unwrap().take().unwrap();
    let wall = from.elapsed().as_micros();
    let (ui, proc) = (cpu(true) - u, cpu(false) - p);
    let values = SAMPLES
        .lock()
        .unwrap()
        .iter()
        .map(|(stage, n)| format!("{stage}:{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    let ticks = TICKS.load(std::sync::atomic::Ordering::Relaxed);
    assert!(POST.lock().unwrap().is_empty());
    // Validate only this process's known HUD, and never persist its text.
    unsafe {
        let item = |n| GetDlgItem(panel, n);
        let shown = |n| IsWindowVisible(item(n)) != 0;
        assert_eq!(shown(203), CANDIDATE);
        assert_eq!(shown(201), !CANDIDATE);
        assert!(shown(202) && shown(204) && shown(205) && shown(206));
        let mut text = [0u16; 16];
        let n = GetWindowTextW(item(203), text.as_mut_ptr(), 16);
        assert_eq!(n, 2);
        assert!(text[..2].iter().copied().eq("EN".encode_utf16()));
        let mut badge = RECT::default();
        let mut title = RECT::default();
        assert_ne!(GetWindowRect(item(203), &mut badge), 0);
        assert_ne!(GetWindowRect(item(202), &mut title), 0);
        if CANDIDATE {
            assert!(badge.right <= title.left);
        }
    }
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("hud.txt")
        .unwrap();
    writeln!(log, "{wall} {ui} {proc} {ticks} {values}").unwrap();
}
pub struct Text(pub usize);
impl Text {
    pub fn try_push(&mut self, _: &[f32]) -> Result<Option<String>, &'static str> {
        self.0 += 1;
        let n = self.0;
        if n == 39 {
            HELD.store(false, Ordering::Release);
        }
        if n > 38 || !(n == 2 || n % 4 == 0) {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis((n * 11 % 17) as u64));
        Ok(Some(format!(
            "{} {n}",
            crate::interface::tr("Проверяю отклик диктовки", "Checking dictation latency")
        )))
    }
    pub fn active_language(&self) -> Option<&'static str> {
        match self.0 {
            0 | 1 => None,
            2..=11 | 24..=31 => Some("en"),
            _ => Some("ru"),
        }
    }
    pub fn try_finish(self) -> Result<(String, Option<&'static str>), &'static str> {
        std::thread::sleep(Duration::from_millis(43));
        Ok((
            crate::interface::tr(
                "Диктовка работает без подключения к сети.",
                "Dictation works offline.",
            )
            .into(),
            Some("en"),
        ))
    }
}

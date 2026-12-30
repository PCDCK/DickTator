mod audio;
mod engine;
mod settings;
mod target;
mod ui;

use crate::recognition::LANGUAGES;
use engine::{Engine, Event, Recording};
use settings::{KEYS, Settings};
use std::{
    process::ExitCode,
    ptr::null_mut,
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};
use target::{Outcome, Target};
use ui::*;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::Threading::CreateMutexW,
        UI::{
            Input::KeyboardAndMouse::*,
            Shell::{NIM_ADD, NIM_MODIFY},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

struct Com;
impl Com {
    fn worker() -> windows::core::Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

const TALK: i32 = 1;
const CANCEL: i32 = 2;
const TIMER: usize = 42;
const MIN_HOLD: Duration = Duration::from_millis(180);

fn down(key: u16) -> bool {
    unsafe { GetAsyncKeyState(key as i32) < 0 }
}

struct Gesture {
    start: Instant,
    released: bool,
    recording: Recording,
    target: Option<Target>,
}

enum Phase {
    Loading,
    Ready,
    Active(Gesture),
    Notice {
        copy: Option<String>,
        until: Instant,
    },
    Failed,
}

struct App {
    ui: Ui,
    engine: Engine,
    prefs: Settings,
    phase: Phase,
    registered: bool,
    tray: bool,
}

impl App {
    fn new(mut ui: Ui) -> Self {
        let engine = Engine::load();
        let prefs = Settings::load();
        ui.settings(&prefs);
        ui.refresh_devices(&prefs.device);
        ui.check(STARTUP, settings::startup());
        let mut app = Self {
            ui,
            prefs,
            engine,
            phase: Phase::Loading,
            registered: false,
            tray: false,
        };
        app.register();
        app.update_tray();
        app.timer(50);
        app
    }

    fn register(&mut self) {
        unsafe {
            UnregisterHotKey(self.ui.main, TALK);
            self.registered = RegisterHotKey(
                self.ui.main,
                TALK,
                MOD_NOREPEAT,
                KEYS[self.prefs.key].1 as u32,
            ) != 0;
        }
    }

    fn update_tray(&mut self) {
        let title = format!(
            "DickTator · {} · {}",
            LANGUAGES[self.prefs.language].to_uppercase(),
            KEYS[self.prefs.key].0
        );
        self.tray =
            (self.tray && self.ui.tray(NIM_MODIFY, &title)) || self.ui.tray(NIM_ADD, &title);
        if !self.tray {
            self.ui.show();
        }
    }

    fn timer(&self, ms: u32) {
        unsafe {
            if ms == 0 {
                KillTimer(self.ui.main, TIMER);
            } else {
                SetTimer(self.ui.main, TIMER, ms, None);
            }
        }
    }

    fn resting_status(&self) {
        let text = match self.phase {
            Phase::Failed => "Ошибка модели. Загрузи сборку заново.",
            Phase::Loading => "Подготовка модели…",
            _ if !self.registered => "Клавиша занята. Выбери другую.",
            _ if !self.tray => "Значок трея недоступен. Оставь окно открытым.",
            _ => "Можно диктовать",
        };
        self.ui.status(text);
    }

    fn reset(&mut self) {
        unsafe {
            UnregisterHotKey(self.ui.main, CANCEL);
        }
        self.ui.hide_overlay();
        self.ui.busy(false);
        if !matches!(self.phase, Phase::Loading | Phase::Failed) {
            self.phase = Phase::Ready;
        }
        if !matches!(self.phase, Phase::Loading) {
            self.timer(0);
        }
        self.resting_status();
    }

    fn notice(&mut self, title: &str, detail: &str, copy: Option<String>) {
        self.reset();
        self.ui
            .present(title, detail, self.prefs.language, copy.is_some());
        let seconds = if copy.is_some() { 30 } else { 4 };
        self.phase = Phase::Notice {
            copy,
            until: Instant::now() + Duration::from_secs(seconds),
        };
        self.timer(100);
    }

    fn begin(&mut self) {
        if !self.registered
            || !matches!(self.phase, Phase::Ready | Phase::Notice { .. })
            || !down(KEYS[self.prefs.key].1)
            || down(VK_ESCAPE)
        {
            return;
        }
        let start = Instant::now();
        let language = self.prefs.language;
        let Some(recording) = self
            .engine
            .start(LANGUAGES[language], self.prefs.device.clone())
        else {
            self.phase = Phase::Failed;
            self.reset();
            self.ui.show();
            return;
        };
        let target = if self.prefs.automatic {
            Target::capture()
        } else {
            None
        };
        self.phase = Phase::Active(Gesture {
            start,
            released: false,
            recording,
            target,
        });
        unsafe {
            RegisterHotKey(self.ui.main, CANCEL, MOD_NOREPEAT, VK_ESCAPE as u32);
        }
        self.ui.busy(true);
        self.ui
            .present("Включаю микрофон…", "Esc — отменить", language, false);
        self.timer(20);
    }

    fn tick(&mut self) {
        match &mut self.phase {
            Phase::Loading => {
                let ok = match self.engine.ready.try_recv() {
                    Ok(ready) => ready,
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => false,
                };
                self.phase = if ok { Phase::Ready } else { Phase::Failed };
                self.reset();
                if !ok {
                    self.ui.show();
                }
            }
            Phase::Notice { until, .. } if Instant::now() >= *until => self.reset(),
            Phase::Active(gesture) => {
                if down(VK_ESCAPE)
                    || down(VK_MENU)
                    || down(VK_CONTROL)
                    || down(VK_LWIN)
                    || down(VK_RWIN)
                {
                    self.reset();
                    return;
                }
                if gesture.target.as_ref().is_some_and(|t| !t.current()) {
                    gesture.target = None;
                }
                if !gesture.released && !down(KEYS[self.prefs.key].1) {
                    if gesture.start.elapsed() < MIN_HOLD {
                        self.reset();
                        return;
                    }
                    gesture.released = true;
                    gesture.recording.finish();
                    self.ui.heading("Распознаю…");
                    self.ui.level(0);
                }
                loop {
                    let event = match gesture.recording.events.try_recv() {
                        Ok(event) => event,
                        Err(TryRecvError::Empty) => return,
                        Err(TryRecvError::Disconnected) => Event::Error("Распознавание прервано"),
                    };
                    match event {
                        Event::Listening if !gesture.released => self.ui.heading("Слушаю"),
                        Event::Level(level) if !gesture.released => self.ui.level(level),
                        Event::Draft(text) if !text.is_empty() => self.ui.draft(&text),
                        Event::Error(error) => {
                            self.notice("Не удалось записать речь", error, None);
                            return;
                        }
                        Event::Finished(text) if gesture.released => {
                            let target = gesture.target.take();
                            self.finish(target, text);
                            return;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn finish(&mut self, target: Option<Target>, text: String) {
        if text.is_empty() {
            self.notice(
                "Не слышу речи",
                "Проверь выбранный микрофон и попробуй ещё раз.",
                None,
            );
            return;
        }
        let outcome = target.map_or(Outcome::Manual, |t| t.insert(&text));
        if outcome == Outcome::Inserted {
            self.reset();
            return;
        }
        let title = if outcome == Outcome::Verify {
            "Проверь вставку"
        } else {
            "Текст готов"
        };
        let detail = crate::recognition::suffix(&text, 120).to_owned();
        self.notice(title, &detail, Some(text));
    }

    fn action(&mut self, id: i32, notification: u32) {
        match id {
            QUIT => unsafe { PostQuitMessage(0) },
            SHOW => {
                self.ui.refresh_devices(&self.prefs.device);
                self.ui.show();
            }
            DISMISS => self.reset(),
            COPY => {
                if let Phase::Notice {
                    copy: Some(text), ..
                } = &self.phase
                {
                    if target::copy(self.ui.overlay, text) {
                        self.reset();
                    } else {
                        self.ui.heading("Буфер обмена занят. Повтори.");
                    }
                }
            }
            IDCANCEL if matches!(self.phase, Phase::Active(_)) => self.reset(),
            _ if matches!(self.phase, Phase::Active(_)) => {}
            IDOK | IDCANCEL => {
                if self.tray {
                    unsafe {
                        ShowWindow(self.ui.main, SW_HIDE);
                    }
                } else {
                    unsafe {
                        PostQuitMessage(0);
                    }
                }
            }
            PRIVACY => self.ui.privacy(),
            STARTUP => {
                if !settings::set_startup(self.ui.checked(STARTUP)) {
                    self.ui.check(STARTUP, settings::startup());
                    self.ui.status("Не удалось изменить автозапуск");
                }
            }
            MIC if notification == CBN_DROPDOWN => self.ui.refresh_devices(&self.prefs.device),
            LANG | KEY | MIC if notification != CBN_SELCHANGE => {}
            LANG | KEY | MIC | AUTO | RUSSIAN | ENGLISH => {
                match id {
                    RUSSIAN => self.prefs.language = 0,
                    ENGLISH => self.prefs.language = 1,
                    LANG => {
                        if let Some(i) = self.ui.selection(LANG).filter(|&i| i < LANGUAGES.len()) {
                            self.prefs.language = i;
                        }
                    }
                    KEY => {
                        if let Some(i) = self.ui.selection(KEY).filter(|&i| i < KEYS.len()) {
                            self.prefs.key = i;
                            self.register();
                        }
                    }
                    MIC => {
                        if let Some(device) =
                            self.ui.selection(MIC).and_then(|i| self.ui.devices.get(i))
                        {
                            self.prefs.device = device.id.clone();
                        }
                    }
                    _ => self.prefs.automatic = self.ui.checked(AUTO),
                }
                self.ui.settings(&self.prefs);
                self.update_tray();
                if self.prefs.save() {
                    self.resting_status();
                } else {
                    self.ui.status("Настройки действуют до перезапуска");
                }
            }
            _ => {}
        }
    }

    fn dispatch(&mut self, msg: &MSG) -> bool {
        if msg.hwnd != self.ui.main && msg.hwnd != self.ui.overlay {
            return false;
        }
        match msg.message {
            ACTION => self.action((msg.wParam & 0xffff) as i32, (msg.wParam >> 16) as u32),
            RESET => {
                self.reset();
                label_test_empty(self.ui.main);
            }
            WM_HOTKEY if msg.wParam == TALK as usize => self.begin(),
            WM_HOTKEY if msg.wParam == CANCEL as usize => self.reset(),
            WM_TIMER if msg.wParam == TIMER => self.tick(),
            TRAY if !matches!(self.phase, Phase::Active(_)) => match msg.lParam as u32 {
                WM_LBUTTONUP => self.action(SHOW, 0),
                WM_RBUTTONUP => self.action(self.ui.menu(self.prefs.language), 0),
                _ => {}
            },
            message if message == self.ui.taskbar_created && message != 0 => {
                self.tray = false;
                self.update_tray();
            }
            _ => return false,
        }
        true
    }
}

fn label_test_empty(main: HWND) {
    unsafe {
        SetDlgItemTextW(main, TEST, w!(""));
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.timer(0);
        unsafe {
            UnregisterHotKey(self.ui.main, TALK);
            UnregisterHotKey(self.ui.main, CANCEL);
        }
    }
}

fn run_loop() -> Result<(), ()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|_| ())?;
        let _com = Com;
        let mut app = App::new(Ui::create().ok_or(())?);
        let tray_only = std::env::args_os().nth(1).as_deref() == Some("--tray".as_ref());
        if !tray_only || !app.tray || !app.registered {
            app.ui.show();
        }
        let mut msg = MSG::default();
        loop {
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                0 => return Ok(()),
                -1 => return Err(()),
                _ => {}
            }
            if !app.dispatch(&msg) && IsDialogMessageW(app.ui.main, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

pub fn run() -> ExitCode {
    unsafe {
        let instance = CreateMutexW(null_mut(), 0, w!("Local\\DickTator.offline"));
        if !instance.is_null() && GetLastError() == ERROR_ALREADY_EXISTS {
            let window = FindWindowW(w!("#32770"), w!("DickTator"));
            if !window.is_null() {
                ShowWindow(window, SW_RESTORE);
                SetForegroundWindow(window);
            }
            CloseHandle(instance);
            return ExitCode::SUCCESS;
        }
        let ok = !instance.is_null() && run_loop().is_ok();
        if !instance.is_null() {
            CloseHandle(instance);
        }
        if ok {
            ExitCode::SUCCESS
        } else {
            MessageBoxW(
                null_mut(),
                w!("Не удалось запустить DickTator."),
                w!("DickTator"),
                MB_ICONERROR,
            );
            ExitCode::FAILURE
        }
    }
}

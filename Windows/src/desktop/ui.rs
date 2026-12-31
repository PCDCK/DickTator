//! Modeless system dialogs. The window procedures only paint or queue actions.
//! Application state stays in the message loop, outside reentrant Win32 calls.
use crate::interface::tr;
mod studio;
use super::{
    audio,
    layout::{self, *},
    paint,
    settings::{KEYS, Settings},
    transcript::{self, Transcript},
    wide,
};
use crate::recognition::{AUTO_INDEX, speech_index, speech_label, suffix};
use std::{
    cell::{Cell, OnceCell},
    ptr::null_mut,
    sync::OnceLock,
};

thread_local! {
    static MINIMIZED: Cell<bool> = const { Cell::new(false) };
}
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, RemoteDesktop::*},
        UI::{
            Controls::*, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

pub const ACTION: u32 = WM_APP + 1;
pub const RESET: u32 = WM_APP + 2;
pub const TRAY: u32 = WM_APP + 3;
pub const RESTORE_TRAY: u32 = WM_APP + 4;
pub const RESTYLE: u32 = WM_APP + 5;
const TRAY_CALLBACK: u32 = WM_APP + 6;
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();
pub const CLEAR: i32 = 118;
pub const KEY: i32 = 108;
pub const MIC: i32 = 110;
pub const AUTO: i32 = 111;
pub const STARTUP: i32 = 112;
pub const TEST: i32 = 115;
pub const PRIVACY: i32 = 116;
pub const QUIT: i32 = 117;
pub const COPY: i32 = 205;
pub const DISMISS: i32 = 206;
pub const SHOW: i32 = 301;
pub const HIDE: i32 = 306;
const EXIT_COMMAND: usize = 0x1d00;
const DROP_BACKGROUND: usize = 0x51b4;

// Keep just the decorative pixels for a quick trip to the tray. Stop motion
// and drop timeline data immediately, including when Explorer is unavailable.
fn on_hide(window: HWND) {
    paint::suspend();
    if super::concealed() || unsafe { SetTimer(window, DROP_BACKGROUND, 8_000, None) } == 0 {
        paint::release();
    }
}
pub const RUSSIAN: i32 = 302;
pub const ENGLISH: i32 = 303;

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_TIMER if w == DROP_BACKGROUND => {
                KillTimer(hwnd, DROP_BACKGROUND);
                if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                    paint::release();
                }
                1
            }
            WM_SHOWWINDOW if w != 0 => {
                KillTimer(hwnd, DROP_BACKGROUND);
                PostMessageW(hwnd, super::discovery::REQUEST, 0, 0);
                0
            }
            WM_SHOWWINDOW => {
                on_hide(hwnd);
                0
            }
            WM_SIZE if w as u32 == SIZE_MINIMIZED => {
                MINIMIZED.set(true);
                on_hide(hwnd);
                0
            }
            WM_NOTIFY if l != 0 && (*(l as *const NMHDR)).code == TTN_GETDISPINFOW => {
                let info = &mut *(l as *mut NMTTDISPINFOW);
                let control = info.hdr.idFrom as HWND;
                if IsChild(hwnd, control) != 0 {
                    describe(control, info);
                    return 1;
                }
                0
            }
            WM_COPYDATA => {
                let handled = super::activation::receive(hwnd, w as HWND, l);
                SetWindowLongPtrW(hwnd, DWLP_MSGRESULT as i32, handled as isize);
                1
            }
            TRAY_CALLBACK => {
                PostMessageW(hwnd, TRAY, w, l);
                1
            }
            WM_GETMINMAXINFO if l != 0 => {
                let info = &mut *(l as *mut MINMAXINFO);
                let (width, height) = layout::get().screen.minimum();
                let (x, y) = layout::frame(hwnd, width, height);
                info.ptMinTrackSize = POINT { x, y };
                1
            }
            WM_SIZE if w as u32 != SIZE_MINIMIZED && layout::get().dpi > 0 => {
                layout::apply(hwnd, layout::get().screen, false);
                // Taskbar fallback and system-wide "minimize all" can
                // restore an iconic window without WM_SHOWWINDOW.
                if MINIMIZED.replace(false) {
                    KillTimer(hwnd, DROP_BACKGROUND);
                    PostMessageW(hwnd, super::discovery::REQUEST, 0, 0);
                }
                0
            }
            WM_SYSCOMMAND if w & 0xfff0 == EXIT_COMMAND => {
                PostMessageW(hwnd, ACTION, QUIT as usize, 0);
                1
            }
            WM_SYSCOMMAND if w as u32 & 0xfff0 == SC_MINIMIZE => {
                PostMessageW(hwnd, ACTION, HIDE as usize, 0);
                1
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DPICHANGED => {
                PostMessageW(hwnd, RESTYLE, 0, 0);
                0 // let the dialog manager scale and move native controls first
            }
            event if event != 0 && TASKBAR_CREATED.get() == Some(&event) => {
                PostMessageW(hwnd, RESTORE_TRAY, 0, 0);
                1
            }
            WM_COMMAND => {
                if !super::concealed() {
                    if (w >> 16) as u32 == EN_CHANGE
                        && matches!((w & 0xffff) as i32, TYPED | ORIGINAL | TRANS)
                    {
                        paint::scroll(GetDlgItem(hwnd, (w & 0xffff) as i32));
                    }
                    PostMessageW(hwnd, ACTION, w, l);
                    if (w >> 16) as u32 == CBN_CLOSEUP {
                        PostMessageW(hwnd, super::discovery::READY, 0, 0);
                    }
                }
                1
            }
            WM_HSCROLL
                if l != 0
                    && GetDlgCtrlID(l as HWND) == SEEK
                    && (w & 0xffff) as u32 == TB_ENDTRACK =>
            {
                // TBM_GETPOS is WM_USER. Read it directly to cover keyboard input too.
                let fraction = SendMessageW(l as HWND, WM_USER, 0, 0).clamp(0, 10_000);
                PostMessageW(hwnd, ACTION, SEEK as usize | ((fraction as usize) << 16), 0);
                1
            }
            WM_HOTKEY if w == super::CANCEL as usize => {
                super::interrupt();
                1
            }
            WM_CLOSE => {
                PostMessageW(hwnd, ACTION, HIDE as usize, 0);
                1
            }
            WM_WTSSESSION_CHANGE => {
                use super::Hold;
                match w as u32 {
                    WTS_SESSION_LOCK | WTS_SESSION_LOGOFF => super::suspend(Hold::Lock),
                    WTS_SESSION_UNLOCK | WTS_SESSION_LOGON => super::resume(Hold::Lock),
                    WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => {
                        super::suspend(Hold::Disconnect)
                    }
                    WTS_CONSOLE_CONNECT | WTS_REMOTE_CONNECT => super::resume(Hold::Disconnect),
                    _ => return 0,
                }
                PostMessageW(hwnd, RESET, 0, 0);
                1
            }
            WM_POWERBROADCAST => {
                match w as u32 {
                    PBT_APMPOWERSTATUSCHANGE => {
                        PostMessageW(hwnd, RESTYLE, 0, 0);
                        return 1;
                    }
                    PBT_APMSUSPEND => super::suspend(super::Hold::Sleep),
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL => {
                        super::resume(super::Hold::Sleep);
                    }
                    _ => return 0,
                }
                PostMessageW(hwnd, RESET, 0, 0);
                1
            }
            WM_PRINTCLIENT if w != 0 => {
                paint::print(hwnd, w as HDC);
                1
            }
            WM_PAINT => {
                paint::background(hwnd);
                1
            }
            WM_ERASEBKGND => 1,
            WM_DRAWITEM if w == 101 && l != 0 => {
                let draw = &*(l as *const DRAWITEMSTRUCT);
                paint::logo(draw, icon(draw.rcItem.right - draw.rcItem.left));
                1
            }
            WM_DRAWITEM
                if l != 0 && (w == WAVE as usize || (METER..=LAST_METER).contains(&(w as i32))) =>
            {
                paint::meter(&*(l as *const DRAWITEMSTRUCT));
                1
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                paint::control_color(w as HDC, l as HWND, msg == WM_CTLCOLORLISTBOX)
            }
            _ => 0,
        }
    }
}

unsafe extern "system" fn banner(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => {
                SetWindowLongPtrW(hwnd, DWLP_MSGRESULT as i32, MA_NOACTIVATE as isize);
                1
            }
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC => paint::panel::color(w as HDC, l as HWND),
            WM_ERASEBKGND => 1,
            WM_PAINT => {
                paint::panel::background(hwnd);
                1
            }
            WM_DRAWITEM if matches!(w as i32, 201 | CAP_SIGNAL) && l != 0 => {
                paint::panel::meter(&*(l as *const DRAWITEMSTRUCT));
                1
            }
            WM_COMMAND => {
                PostMessageW(hwnd, ACTION, w, l);
                1
            }
            WM_LBUTTONDOWN if !GetDlgItem(hwnd, 501).is_null() => {
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, l);
                1
            }
            _ => 0,
        }
    }
}

// Text labels stay available to accessibility clients even when a button
// draws just a glyph. Query the name on hover so pause/mute never go stale.
fn tooltips(window: HWND) -> HWND {
    unsafe {
        let tips = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            null_mut(),
            WS_POPUP | TTS_NOPREFIX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            window,
            null_mut(),
            GetModuleHandleW(null_mut()),
            null_mut(),
        );
        if tips.is_null() {
            return tips;
        }
        SendMessageW(
            tips,
            TTM_SETMAXTIPWIDTH,
            0,
            scale(340, layout::dpi(window)) as isize,
        );
        let mut control = GetWindow(window, GW_CHILD);
        while !control.is_null() {
            add_tooltip(window, tips, control);
            control = GetWindow(control, GW_HWNDNEXT);
        }
        tips
    }
}

fn add_tooltip(window: HWND, tips: HWND, control: HWND) {
    unsafe {
        let id = GetDlgCtrlID(control);
        if !tips.is_null()
            && matches!(id, 108 | 110 | 111 | OPEN_COMPACT | OPEN_STUDIO | FOLDER |
                PAUSE | REFRESH | INPUT..=SECOND_APP | REMOVE..=LAST_REMOVE | TRANSLATE | FLOAT |
                GAIN..=LAST_MUTE | COPY_ORIGINAL | COPY_TRANSLATED | CLEAR_RESULT | CHOOSE | EXPAND |
                SPEECH_AUTO | AUTO_LANE..=SOURCE_AUTO | AUTO_LANGUAGE | SWAP | REPLAY | AUDIO_STREAM | SOLO | FIRST_WAVE..=LAST_WAVE)
        {
            let tool = TTTOOLINFOW {
                cbSize: size_of::<TTTOOLINFOW>() as _,
                uFlags: TTF_IDISHWND | TTF_SUBCLASS,
                hwnd: window,
                uId: control as usize,
                lpszText: (-1isize) as *mut u16, // LPSTR_TEXTCALLBACKW
                ..Default::default()
            };
            SendMessageW(tips, TTM_ADDTOOLW, 0, (&raw const tool) as _);
        }
    }
}

fn describe(control: HWND, info: &mut NMTTDISPINFOW) {
    let id = unsafe { GetDlgCtrlID(control) };
    let hint = match id {
        111 => tr(
            "При выключенной вставке фразу можно скопировать с баннера за 30 секунд",
            "With auto-insert off, copy the text from the panel within 30 seconds.",
        ),
        OPEN_COMPACT => tr(
            "К компактной диктовке. Запись продолжится",
            "Return to dictation and keep recording",
        ),
        OPEN_STUDIO => tr(
            "Запись, субтитры, файлы и перевод",
            "Recording, live captions, files and translation",
        ),
        REFRESH => tr(
            "Обновить микрофоны и приложения",
            "Refresh microphones and apps",
        ),
        REMOVE if layout::get().screen.lanes[0] => tr("Отключить микрофон", "Turn off microphone"),
        REMOVE => tr("Включить микрофон", "Turn on microphone"),
        TRANSLATE => tr(
            "Переводить между русским и английским на компьютере",
            "Translate between Russian and English on this computer",
        ),
        FLOAT => tr(
            "Показать субтитры поверх других окон",
            "Show live captions above other windows",
        ),
        GAIN..=LAST_GAIN => tr("Громкость дорожки", "Track gain"),
        COPY_ORIGINAL => tr("Скопировать исходный текст", "Copy original"),
        COPY_TRANSLATED => tr("Скопировать перевод", "Copy translation"),
        CHOOSE => tr(
            "Выбери или перетащи аудио, видео, SRT, VTT или проект .dicktator",
            "Choose or drop audio, video, SRT, VTT or a .dicktator project",
        ),
        SPEECH_AUTO | AUTO_LANE..=SOURCE_AUTO => tr(
            "Определять русский и английский по речи, в том числе при смене языка",
            "Detect Russian and English from speech, including language changes",
        ),
        AUTO_LANGUAGE => tr(
            "Определять направление перевода по введённому тексту",
            "Detect translation direction from the input text",
        ),
        SWAP => tr("Поменять языки местами", "Swap languages"),
        _ => {
            unsafe {
                GetWindowTextW(control, info.szText.as_mut_ptr(), info.szText.len() as _);
            }
            return;
        }
    };
    for (out, c) in info.szText.iter_mut().zip(hint.encode_utf16().chain([0])) {
        *out = c;
    }
    info.szText[79] = 0;
}

pub fn label(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        // Native labels paint synchronously on WM_SETTEXT. Avoid flashing
        // the default theme or resetting assistive technology on every tick.
        let child = GetDlgItem(hwnd, id);
        if child.is_null() {
            return;
        }
        // The UTF-8 byte count bounds the number of UTF-16 units. Leave
        // room for one extra unit to rule out a matching truncated prefix.
        let mut old = [0u16; 512];
        if text.len() < old.len() - 1 {
            let len = GetWindowTextW(child, old.as_mut_ptr(), old.len() as _).max(0) as usize;
            if text.encode_utf16().eq(old[..len].iter().copied()) {
                return;
            }
        }
        SetWindowTextW(child, wide(text).as_ptr());
    }
}

fn icon(size: i32) -> HICON {
    unsafe {
        LoadImageW(
            GetModuleHandleW(null_mut()),
            1 as _,
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )
    }
}

// Shell copies the icon. Paint the badge on a private bitmap and keep the
// original resource, app icon, taskbar and file icon unchanged.
fn tray_badge(base: HICON, paused: bool) -> HICON {
    unsafe {
        let mut info = ICONINFO::default();
        if GetIconInfo(base, &mut info) == 0 {
            return null_mut();
        }
        let mut result = null_mut();
        let dc = GetDC(null_mut());
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 32,
                biHeight: -32,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = [0u32; 32 * 32];
        if !dc.is_null()
            && !info.hbmColor.is_null()
            && GetDIBits(
                dc,
                info.hbmColor,
                0,
                32,
                pixels.as_mut_ptr().cast(),
                &mut header,
                DIB_RGB_COLORS,
            ) == 32
        {
            for (i, pixel) in pixels.iter_mut().enumerate() {
                let (dx, dy) = ((i % 32) as i32 - 24, (i / 32) as i32 - 7);
                let r = dx * dx + dy * dy;
                if r <= 49 {
                    *pixel = if r > 25 {
                        0xff241d37
                    } else if paused {
                        0xffffcd63
                    } else {
                        0xffff3558
                    };
                }
            }
            if SetDIBits(
                dc,
                info.hbmColor,
                0,
                32,
                pixels.as_ptr().cast(),
                &header,
                DIB_RGB_COLORS,
            ) == 32
            {
                result = CreateIconIndirect(&info);
            }
        }
        if !dc.is_null() {
            ReleaseDC(null_mut(), dc);
        }
        DeleteObject(info.hbmColor);
        DeleteObject(info.hbmMask);
        result
    }
}

// Save character positions, never a second copy of the user's text.
// Rich Edit also resets the scroll offset when a new color table is loaded.
pub struct TranscriptView {
    start: u32,
    end: u32,
    first: isize,
    scroll: Option<POINT>,
    dpi: u32,
}

pub struct Ui {
    pub main: HWND,
    pub overlay: HWND,
    pub devices: Vec<audio::Device>,
    pub caption: HWND,
    fonts: Option<paint::Fonts>,
    tips: HWND,
    rich: OnceCell<bool>,
}

impl Ui {
    pub fn create() -> Option<Self> {
        unsafe {
            InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_BAR_CLASSES,
            });
            let app = GetModuleHandleW(null_mut());
            layout::initialize();
            let main = CreateDialogParamW(app, 100 as _, null_mut(), Some(dialog), 0);
            let overlay = CreateDialogParamW(app, 200 as _, null_mut(), Some(banner), 0);
            let caption = CreateDialogParamW(app, 500 as _, null_mut(), Some(banner), 0);
            if main.is_null() || overlay.is_null() || caption.is_null() {
                for window in [main, overlay, caption] {
                    if !window.is_null() {
                        DestroyWindow(window);
                    }
                }
                return None;
            }
            TASKBAR_CREATED.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated")));
            WTSRegisterSessionNotification(main, NOTIFY_FOR_THIS_SESSION);
            let system_menu = GetSystemMenu(main, 0);
            if !system_menu.is_null() {
                AppendMenuW(system_menu, MF_SEPARATOR, 0, null_mut());
                AppendMenuW(
                    system_menu,
                    MF_STRING,
                    EXIT_COMMAND,
                    ui_wide!("Завершить DickTator", "Quit DickTator"),
                );
            }
            DragAcceptFiles(main, 1);
            let mut ui = Self {
                main,
                overlay,
                devices: vec![],
                caption,
                fonts: None,
                tips: null_mut(),
                rich: OnceCell::new(),
            };
            // Keep the dialog templates ASCII. Windows resource compilers
            // disagree on the source code page when cross-compiling.
            for (id, text) in [
                (103, tr("На устройстве", "On device")),
                (104, tr("Подготовка модели…", "Loading model…")),
                (SPEECH_LABEL, tr("Речь", "Speech")),
                (SPEECH_AUTO, speech_label(AUTO_INDEX)),
                (107, tr("Клавиша диктовки", "Dictation key")),
                (109, tr("Микрофон", "Microphone")),
                (111, tr("Вставлять автоматически", "Insert automatically")),
                (
                    112,
                    tr("Запускать при входе в Windows", "Launch at sign-in"),
                ),
                (113, tr("Проверка диктовки", "Test dictation")),
                (116, tr("Доступ к микрофону", "Microphone access")),
                (OPEN_STUDIO, tr("Открыть студию", "Open Studio")),
                (OPEN_COMPACT, tr("Компактный вид", "Compact view")),
                (118, tr("Очистить", "Clear")),
                (
                    119,
                    tr(
                        "Диктовка и субтитры держат звук только в памяти.",
                        "Dictation and live captions keep audio in memory only.",
                    ),
                ),
                (
                    120,
                    tr(
                        "«Запись» сохраняет WAV и текст в выбранную папку.",
                        "Recording saves WAV files and text in the selected folder.",
                    ),
                ),
                (1, tr("Готово", "Done")),
                (205, tr("Скопировать", "Copy")),
                (206, tr("Закрыть", "Close")),
                (RECORD, tr("Запись", "Recording")),
                (LIVE, tr("Субтитры", "Captions")),
                (FILE, tr("Файлы", "Files")),
                (TEXT, tr("Перевод", "Translation")),
                (DICTATION, tr("Диктовка", "Dictation")),
                (TITLE, tr("Диктовка", "Dictation")),
            ] {
                label(
                    if id == COPY || id == DISMISS {
                        overlay
                    } else {
                        main
                    },
                    id,
                    text,
                );
            }
            layout::center(main);
            ui.style();
            ui.tips = tooltips(main);
            SendDlgItemMessageW(main, TEST, EM_SETLIMITTEXT, 8 * 1024 * 1024, 0);
            ui.choices(KEY, &KEYS.map(|item| item.0));
            Some(ui)
        }
    }

    fn rich(&self) -> bool {
        self.rich.get().copied().unwrap_or(false)
    }

    pub fn style(&mut self) {
        unsafe {
            let fonts = paint::Fonts::apply(self.main);
            fonts.popup(self.overlay, self.caption);
            self.fonts = Some(fonts);
            if self.rich() {
                transcript::style(self.main);
            }
            layout::apply(self.main, layout::get().screen, true);
            InvalidateRect(GetDlgItem(self.main, 101), null_mut(), 0);
            SendMessageW(self.main, WM_SETICON, ICON_BIG as usize, icon(32) as isize);
            SendMessageW(
                self.main,
                WM_SETICON,
                ICON_SMALL as usize,
                icon(16) as isize,
            );
        }
    }

    pub fn presented(&self) -> bool {
        unsafe { IsWindowVisible(self.main) != 0 && IsIconic(self.main) == 0 }
    }

    pub fn show(&self) {
        if super::concealed() {
            return;
        }
        unsafe {
            if IsWindowVisible(self.main) == 0 || IsIconic(self.main) != 0 {
                ShowWindow(
                    self.main,
                    if IsIconic(self.main) != 0 {
                        SW_RESTORE
                    } else {
                        SW_SHOW
                    },
                );
            }
            SetForegroundWindow(self.main);
            if layout::get().screen.page == DICTATION {
                SetFocus(GetDlgItem(self.main, TEST));
            }
        }
    }

    pub fn privacy(&self) {
        unsafe {
            ShellExecuteW(
                self.main,
                w!("open"),
                w!("ms-settings:privacy-microphone"),
                null_mut(),
                null_mut(),
                SW_SHOWNORMAL,
            );
        }
    }

    pub fn clear_test(&self) {
        label(self.main, TEST, "");
    }

    pub fn status(&self, text: &str, indicator: paint::Indicator) {
        paint::indicator(self.main, indicator);
        label(self.main, 104, text);
    }

    pub fn position(&self, position: u64, duration: u64) {
        use super::project::timestamp;
        let text = format!("{} / {}", timestamp(position), timestamp(duration));
        if self.read(POSITION) != text {
            self.title(POSITION, &text);
        }
        unsafe {
            let slider = GetDlgItem(self.main, SEEK);
            let fraction = (position.saturating_mul(10_000) / duration.max(1)) as isize;
            if GetCapture() != slider && SendMessageW(slider, WM_USER, 0, 0) != fraction {
                SendMessageW(slider, TBM_SETPOS, 1, fraction);
            }
        }
    }

    pub fn choices(&self, id: i32, items: &[&str]) {
        unsafe {
            SendDlgItemMessageW(self.main, id, CB_RESETCONTENT, 0, 0);
            for item in items {
                SendDlgItemMessageW(self.main, id, CB_ADDSTRING, 0, wide(item).as_ptr() as isize);
            }
        }
    }

    pub fn set_devices(&mut self, mut inputs: Vec<audio::Device>, selected: &str, loading: bool) {
        inputs.insert(
            0,
            audio::Device {
                id: String::new(),
                name: tr("По умолчанию в Windows", "Windows default").into(),
            },
        );
        let index = inputs
            .iter()
            .position(|d| d.id == selected)
            .unwrap_or_else(|| {
                inputs.push(audio::Device {
                    id: selected.into(),
                    name: if loading {
                        tr("Проверяю микрофон…", "Checking microphone…")
                    } else {
                        tr("Микрофон отключён", "Microphone disconnected")
                    }
                    .into(),
                });
                inputs.len() - 1
            });
        let names: Vec<_> = inputs.iter().map(|d| d.name.as_str()).collect();
        self.choices(MIC, &names);
        self.select(MIC, index);
        self.devices = inputs;
    }

    pub fn select(&self, id: i32, index: usize) {
        if self.selection(id) != Some(index) {
            unsafe {
                SendDlgItemMessageW(self.main, id, CB_SETCURSEL, index, 0);
            }
        }
    }

    pub fn selection(&self, id: i32) -> Option<usize> {
        unsafe {
            SendDlgItemMessageW(self.main, id, CB_GETCURSEL, 0, 0)
                .try_into()
                .ok()
        }
    }

    pub fn check(&self, id: i32, checked: bool) {
        if self.checked(id) != checked {
            unsafe {
                CheckDlgButton(self.main, id, u32::from(checked));
            }
        }
    }

    pub fn checked(&self, id: i32) -> bool {
        unsafe { IsDlgButtonChecked(self.main, id) == BST_CHECKED }
    }

    pub fn settings(&self, prefs: &Settings) {
        self.check(SPEECH_AUTO, prefs.language == AUTO_INDEX);
        self.check(RUSSIAN, prefs.language == 0);
        self.check(ENGLISH, prefs.language == 1);
        self.select(KEY, prefs.key);
        self.check(AUTO, prefs.automatic);
        unsafe {
            InvalidateRect(GetDlgItem(self.main, TEST), null_mut(), 0);
        }
        self.dictation_hint(prefs, false);
    }

    pub fn dictation_hint(&self, prefs: &Settings, streaming: bool) {
        let key = KEYS[prefs.key].0;
        label(
            self.main,
            114,
            &if streaming {
                tr(
                    "Для диктовки останови запись или субтитры.",
                    "Stop recording or live captions to dictate.",
                )
                .into()
            } else {
                ui_format!(
                    "Удерживай {key}   ·   Esc — отмена",
                    "Hold {key}   ·   Esc to cancel"
                )
            },
        );
    }

    pub fn busy(&self, busy: bool) {
        for id in [
            SPEECH_AUTO,
            RUSSIAN,
            ENGLISH,
            KEY,
            MIC,
            AUTO,
            STARTUP,
            PRIVACY,
        ] {
            self.enable(id, !busy);
        }
        if busy {
            self.enable(CLEAR, false);
        } else {
            self.refresh_editor();
        }
    }

    pub fn title(&self, id: i32, text: &str) {
        label(self.main, id, text);
    }

    pub fn read(&self, id: i32) -> String {
        self.read_prefix(id, 8 * 1024 * 1024)
    }

    pub fn read_prefix(&self, id: i32, limit: i32) -> String {
        unsafe {
            let field = GetDlgItem(self.main, id);
            if field.is_null() {
                return String::new();
            }
            let len = GetWindowTextLengthW(field).clamp(0, limit);
            if len == 0 {
                return String::new();
            }
            let mut data = vec![0u16; len as usize + 1];
            let count = GetWindowTextW(field, data.as_mut_ptr(), len + 1);
            String::from_utf16_lossy(&data[..count.max(0) as usize])
        }
    }

    pub fn enable(&self, id: i32, enabled: bool) {
        unsafe {
            let control = GetDlgItem(self.main, id);
            if (IsWindowEnabled(control) != 0) != enabled {
                EnableWindow(control, enabled.into());
            }
        }
    }

    pub fn refresh_editor(&self) {
        self.enable(CLEAR, unsafe {
            GetWindowTextLengthW(GetDlgItem(self.main, TEST)) > 0
        });
    }

    pub fn repaint(&self) {
        unsafe {
            InvalidateRect(self.main, null_mut(), 0);
        }
    }

    pub fn focus_query(&self) {
        self.focus_text(QUERY);
    }

    pub fn focus_text(&self, id: i32) {
        unsafe {
            let field = GetDlgItem(self.main, id);
            SetFocus(field);
            SendMessageW(field, EM_SETSEL, 0, -1);
        }
    }

    pub fn reveal(&self, transcript: &Transcript, row: usize) {
        if let Some((start, end)) = transcript.range(row, self.rich()) {
            unsafe {
                let edit = GetDlgItem(self.main, RESULT);
                SetFocus(edit);
                SendMessageW(edit, EM_SETSEL, start as usize, end as isize);
                SendMessageW(edit, EM_SCROLLCARET, 0, 0);
            }
        }
    }

    pub fn selected_phrase(&self, transcript: &Transcript) -> usize {
        let mut position = 0u32;
        unsafe {
            SendDlgItemMessageW(
                self.main,
                RESULT,
                EM_GETSEL,
                (&raw mut position) as usize,
                0,
            );
        }
        transcript.phrase_at(position, self.rich())
    }

    pub fn transcript_view(&self) -> TranscriptView {
        unsafe {
            let edit = GetDlgItem(self.main, RESULT);
            let (mut start, mut end) = (0u32, 0u32);
            SendMessageW(
                edit,
                EM_GETSEL,
                (&raw mut start) as usize,
                (&raw mut end) as isize,
            );
            let line = SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
            let first = SendMessageW(edit, EM_LINEINDEX, line as usize, 0);
            let mut point = POINT::default();
            let scroll = if self.rich() {
                use windows::Win32::UI::Controls::RichEdit::EM_GETSCROLLPOS;
                (SendMessageW(edit, EM_GETSCROLLPOS, 0, (&raw mut point) as isize) != 0)
                    .then_some(point)
            } else {
                None
            };
            TranscriptView {
                start,
                end,
                first,
                scroll,
                dpi: GetDpiForWindow(edit),
            }
        }
    }

    pub fn restore_transcript_view(&self, view: TranscriptView) {
        unsafe {
            let edit = GetDlgItem(self.main, RESULT);
            SendMessageW(edit, EM_SETSEL, view.start as usize, view.end as isize);
            // Restore partial lines exactly on a theme change. When moving
            // between displays, re-anchor by character after the text reflows.
            if let Some(point) = view.scroll
                && view.dpi == GetDpiForWindow(edit)
            {
                use windows::Win32::UI::Controls::RichEdit::EM_SETSCROLLPOS;
                SendMessageW(edit, EM_SETSCROLLPOS, 0, (&raw const point) as isize);
            }
            if view.first >= 0 {
                let target = if self.rich() {
                    use windows::Win32::UI::Controls::RichEdit::EM_EXLINEFROMCHAR;
                    SendMessageW(edit, EM_EXLINEFROMCHAR, 0, view.first)
                } else {
                    SendMessageW(edit, EM_LINEFROMCHAR, view.first as usize, 0)
                };
                let now = SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
                if target >= 0 && target != now {
                    SendMessageW(edit, EM_LINESCROLL, 0, target - now);
                }
            }
        }
    }

    pub fn highlight(&self, previous: &[transcript::Marker], active: &[transcript::Marker]) {
        if self.rich() {
            transcript::highlight(unsafe { GetDlgItem(self.main, RESULT) }, previous, active);
        }
    }

    // Attach each native control just once and preserve it on later visits.
    fn ensure(&self, group: studio::Group) -> bool {
        use studio::Group::*;
        let main = self.main;
        if group.loaded(main) {
            return true;
        }
        let Some(fonts) = self.fonts.as_ref() else {
            return false;
        };
        let Some(added) = studio::install(main, group) else {
            self.status(
                tr("Не удалось открыть студию", "Unable to open Studio"),
                paint::Indicator::Attention,
            );
            return false;
        };
        let dpi = layout::dpi(main);
        for control in added {
            fonts.attach(control, dpi);
            add_tooltip(main, self.tips, control);
        }
        unsafe {
            match group {
                Review => {
                    SendDlgItemMessageW(main, SEEK, TBM_SETRANGEMAX, 0, 10_000);
                    SendDlgItemMessageW(main, SEEK, TBM_SETLINESIZE, 0, 100);
                    SendDlgItemMessageW(main, SEEK, TBM_SETPAGESIZE, 0, 500);
                    SendDlgItemMessageW(main, QUERY, EM_SETLIMITTEXT, 256, 0);
                    for id in [ORIGINAL, TRANS] {
                        SendDlgItemMessageW(main, id, EM_SETLIMITTEXT, 8192, 0);
                    }
                }
                Import => {
                    SendDlgItemMessageW(main, TYPED, EM_SETLIMITTEXT, 8 * 1024 * 1024, 0);
                }
                Common => {
                    // Install before Studio appears so the result handle stays
                    // stable. Use the native edit when msftedit.dll is absent.
                    SendDlgItemMessageW(main, RESULT, EM_SETLIMITTEXT, 8 * 1024 * 1024, 0);
                    let rich = transcript::install(main);
                    if rich {
                        transcript::style(main);
                    }
                    let _ = self.rich.set(rich);
                }
                Capture => {}
            }
        }
        true
    }

    pub fn prepare_studio(&self, page: i32) -> bool {
        use studio::Group::*;
        let sources = match page {
            RECORD | LIVE => Capture,
            FILE | TEXT => Import,
            _ => return true,
        };
        self.ensure(sources) && self.ensure(Common)
    }

    pub fn prepare_review(&self) -> bool {
        self.ensure(studio::Group::Review)
    }

    pub fn result(&self, text: &Transcript, tail: bool, interactive: bool) {
        unsafe {
            let edit = GetDlgItem(self.main, RESULT);
            let selection = (GetFocus() == edit)
                .then(|| self.transcript_view())
                .filter(|view| view.start != view.end);
            SendMessageW(edit, WM_SETREDRAW, 0, 0);
            if !self.rich() || !text.stream(edit, interactive) {
                self.title(RESULT, &text.plain.replace('\n', "\r\n"));
            }
            if let Some(view) = selection {
                self.restore_transcript_view(view);
            } else if tail {
                let len = GetWindowTextLengthW(edit);
                SendMessageW(edit, EM_SETSEL, len as usize, len as isize);
                SendMessageW(edit, EM_SCROLLCARET, 0, 0);
            } else {
                SendMessageW(edit, EM_SETSEL, 0, 0);
                SendMessageW(edit, EM_SCROLLCARET, 0, 0);
            }
            SendMessageW(edit, WM_SETREDRAW, 1, 0);
            InvalidateRect(edit, null_mut(), 1);
        }
    }

    pub fn captions(&self, original: &str, translated: &str, paused: bool) {
        unsafe {
            let panel = self.caption;
            SetWindowLongPtrW(panel, GWLP_USERDATA, paused as isize);
            label(panel, 501, original);
            label(panel, 502, translated);
            label(
                panel,
                503,
                if paused {
                    tr("Продолжить", "Resume")
                } else {
                    tr("Пауза", "Pause")
                },
            );
            label(panel, 504, tr("Стоп", "Stop"));
            label(panel, 505, tr("Закрыть", "Close"));
            paint::panel::show(panel, true, !translated.is_empty());
        }
    }

    pub fn hide_captions(&self) {
        unsafe {
            ShowWindow(self.caption, SW_HIDE);
        }
        label(self.caption, 501, "");
        label(self.caption, 502, "");
        paint::panel::reset_signal();
    }

    pub fn level(&self, level: u8) {
        paint::panel::level(self.overlay, level);
    }

    pub fn draft(&self, text: &str) {
        let detail = suffix(text, 225);
        label(self.overlay, 204, detail);
        paint::panel::resize(self.overlay);
    }

    pub fn heading(&self, text: &str, indicator: paint::Indicator) {
        label(self.overlay, 202, text);
        self.status(text, indicator);
    }

    pub fn present(
        &self,
        title: &str,
        detail: &str,
        lang: usize,
        copy: bool,
        indicator: paint::Indicator,
    ) {
        self.heading(title, indicator);
        label(self.overlay, 204, suffix(detail, 225));
        paint::panel::reset();
        label(self.overlay, 203, speech_label(lang));
        paint::panel::show(self.overlay, false, copy);
    }

    pub fn speech_badge(&self, code: &str) {
        label(self.overlay, 203, speech_label(speech_index(Some(code))));
    }

    pub fn hide_overlay(&self) {
        unsafe {
            ShowWindow(self.overlay, SW_HIDE);
        }
        self.draft("");
        paint::panel::reset();
    }

    pub fn tray(&self, operation: u32, tip: &str, badge: Option<bool>) -> bool {
        let mut info = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.main,
            uID: 1,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: TRAY_CALLBACK,
            hIcon: icon(32),
            ..Default::default()
        };
        for (slot, unit) in info.szTip.iter_mut().take(127).zip(tip.encode_utf16()) {
            *slot = unit;
        }
        let temporary = badge.map_or(null_mut(), |pause| tray_badge(info.hIcon, pause));
        if !temporary.is_null() {
            info.hIcon = temporary;
        }
        unsafe {
            let ok = Shell_NotifyIconW(operation, &info) != 0;
            if !temporary.is_null() {
                DestroyIcon(temporary);
            }
            ok
        }
    }

    pub fn gain(&self, id: i32, current: u16) -> Option<u16> {
        const VALUES: [u16; 7] = [25, 50, 75, 100, 125, 150, 200];
        unsafe {
            let mut area = RECT::default();
            if GetWindowRect(GetDlgItem(self.main, id), &mut area) == 0 {
                return None;
            }
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            AppendMenuW(
                menu,
                MF_DISABLED,
                0,
                ui_wide!("Уровень записи", "Recording level"),
            );
            for value in VALUES {
                let flags = if value == current {
                    MF_CHECKED
                } else {
                    MF_STRING
                };
                AppendMenuW(
                    menu,
                    flags,
                    value as usize,
                    wide(&format!("{value}%")).as_ptr(),
                );
            }
            let selected = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY,
                area.left,
                area.bottom,
                0,
                self.main,
                null_mut(),
            ) as u16;
            DestroyMenu(menu);
            VALUES.contains(&selected).then_some(selected)
        }
    }

    pub fn menu(&self, lang: usize, active: bool, paused: bool, stream: bool) -> i32 {
        unsafe {
            let menu = CreatePopupMenu();
            AppendMenuW(
                menu,
                MF_STRING,
                OPEN_COMPACT as usize,
                ui_wide!("Открыть диктовку", "Open dictation"),
            );
            AppendMenuW(
                menu,
                MF_STRING,
                OPEN_STUDIO as usize,
                ui_wide!("Открыть студию", "Open Studio"),
            );
            if active {
                if stream {
                    let title = if paused {
                        ui_wide!("Продолжить", "Resume")
                    } else {
                        ui_wide!("Пауза", "Pause")
                    };
                    AppendMenuW(menu, MF_STRING, TRAY_PAUSE as usize, title);
                }
                AppendMenuW(
                    menu,
                    MF_STRING,
                    TRAY_STOP as usize,
                    ui_wide!("Остановить", "Stop"),
                );
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
            for (i, id, name) in [
                (
                    AUTO_INDEX,
                    SPEECH_AUTO,
                    tr("Авто · RU и EN", "Auto · RU and EN"),
                ),
                (0, RUSSIAN, tr("Русский", "Russian")),
                (1, ENGLISH, tr("Английский", "English")),
            ] {
                let flags = if lang == i { MF_CHECKED } else { MF_STRING };
                AppendMenuW(menu, flags, id as usize, wide(name).as_ptr());
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
            AppendMenuW(
                menu,
                MF_STRING,
                QUIT as usize,
                ui_wide!("Завершить DickTator", "Quit DickTator"),
            );
            let mut point = POINT::default();
            GetCursorPos(&mut point);
            SetForegroundWindow(self.main);
            let id = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                point.x,
                point.y,
                0,
                self.main,
                null_mut(),
            );
            PostMessageW(self.main, WM_NULL, 0, 0);
            DestroyMenu(menu);
            id
        }
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        self.tray(NIM_DELETE, "", None);
        unsafe {
            WTSUnRegisterSessionNotification(self.main);
            DestroyWindow(self.overlay);
            DestroyWindow(self.caption);
            DestroyWindow(self.main);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resources_and_localized_labels_are_available_without_a_microphone() {
        let ui = Ui::create().expect("both dialog resources");
        let mut label = [0u16; 64];
        unsafe {
            let count = GetDlgItemTextW(ui.main, 103, label.as_mut_ptr(), label.len() as i32);
            assert_eq!(
                String::from_utf16_lossy(&label[..count as usize]),
                tr("На устройстве", "On device")
            );
            assert!(!GetDlgItem(ui.overlay, COPY).is_null());
            assert!(!icon(32).is_null());
            assert_eq!(IsWindowVisible(ui.overlay), 0);
        }
        ui.check(ENGLISH, true);
        assert!(ui.checked(ENGLISH));
        ui.busy(true);
        assert_eq!(unsafe { IsWindowEnabled(GetDlgItem(ui.main, KEY)) }, 0);
        ui.busy(false);
        assert_ne!(unsafe { IsWindowEnabled(GetDlgItem(ui.main, KEY)) }, 0);

        let mut tip = NMTTDISPINFOW::default();
        describe(unsafe { GetDlgItem(ui.main, AUTO) }, &mut tip);
        let end = tip.szText.iter().position(|&c| c == 0).unwrap();
        assert!(
            String::from_utf16_lossy(&tip.szText[..end]).ends_with(tr("30 секунд", "30 seconds."))
        );

        assert!(ui.prepare_review());
        let mut cue = [0u16; 64];
        unsafe {
            let edit = GetDlgItem(ui.main, QUERY);
            let style = GetWindowLongW(edit, GWL_STYLE) as u32;
            assert_eq!(style & (WS_VSCROLL | ES_MULTILINE as u32), 0);
            assert_ne!(
                SendMessageW(
                    edit,
                    EM_GETCUEBANNER,
                    cue.as_mut_ptr() as usize,
                    cue.len() as isize
                ),
                0
            );
        }
        let end = cue.iter().position(|&c| c == 0).unwrap();
        assert_eq!(
            String::from_utf16_lossy(&cue[..end]),
            tr("Найти в тексте и переводе", "Search text and translation")
        );
    }
}

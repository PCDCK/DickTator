//! Modeless system dialogs. The window procedures only paint or queue actions.
//! Application state stays in the message loop, outside reentrant Win32 calls.
use super::{
    audio,
    settings::{KEYS, Settings},
    wide,
};
use crate::recognition::{LANGUAGES, suffix};
use std::{ptr::null_mut, sync::OnceLock};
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
pub const LANG: i32 = 106;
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
pub const RUSSIAN: i32 = 302;
pub const ENGLISH: i32 = 303;

const INK: u32 = 0x341e26;
const MINT: u32 = 0xdfed64;
const SURFACE: u32 = 0x302021;
const WHITE: u32 = 0xffffff;

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        match msg {
            TRAY_CALLBACK => {
                PostMessageW(hwnd, TRAY, w, l);
                1
            }
            WM_DPICHANGED => {
                PostMessageW(hwnd, RESTYLE, 0, 0);
                0 // let the dialog manager scale and move native controls first
            }
            event if event != 0 && TASKBAR_CREATED.get() == Some(&event) => {
                PostMessageW(hwnd, RESTORE_TRAY, 0, 0);
                1
            }
            WM_COMMAND => {
                PostMessageW(hwnd, ACTION, w, l);
                1
            }
            WM_CLOSE => {
                PostMessageW(hwnd, ACTION, IDCANCEL as usize, 0);
                1
            }
            WM_WTSSESSION_CHANGE
                if matches!(
                    w as u32,
                    WTS_SESSION_LOCK
                        | WTS_SESSION_LOGOFF
                        | WTS_CONSOLE_DISCONNECT
                        | WTS_REMOTE_DISCONNECT
                ) =>
            {
                PostMessageW(hwnd, RESET, 0, 0);
                1
            }
            WM_POWERBROADCAST if w as u32 == PBT_APMSUSPEND => {
                PostMessageW(hwnd, RESET, 0, 0);
                1
            }
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
                let dc = w as HDC;
                let color = match GetDlgCtrlID(l as HWND) {
                    104 => 0x685900,
                    103 | 114 => 0x705c62,
                    _ => INK,
                };
                SetTextColor(dc, color);
                SetBkColor(dc, WHITE);
                GetStockObject(WHITE_BRUSH) as isize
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
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC => {
                let dc = w as HDC;
                SetBkColor(dc, SURFACE);
                SetDCBrushColor(dc, SURFACE);
                SetTextColor(
                    dc,
                    if GetDlgCtrlID(l as HWND) == 202 {
                        MINT
                    } else {
                        WHITE
                    },
                );
                GetStockObject(DC_BRUSH) as isize
            }
            WM_DRAWITEM if w == 201 && l != 0 => {
                let draw = &*(l as *const DRAWITEMSTRUCT);
                let level = GetWindowLongPtrW(draw.hwndItem, GWLP_USERDATA).clamp(0, 100) as i32;
                let brush = GetStockObject(DC_BRUSH);
                SetDCBrushColor(draw.hDC, SURFACE);
                FillRect(draw.hDC, &draw.rcItem, brush);
                let unit = draw.rcItem.right / 10;
                let mid = draw.rcItem.bottom / 2;
                for (i, weight) in [3, 6, 10, 6, 3].into_iter().enumerate() {
                    let x = i as i32 * 2 * unit;
                    let h = 1 + (mid - 1) * weight * level / 1000;
                    let rect = RECT {
                        left: x,
                        right: x + unit,
                        top: mid - h,
                        bottom: mid + h,
                    };
                    SetDCBrushColor(draw.hDC, if i == 2 { 0x9984ff } else { MINT });
                    FillRect(draw.hDC, &rect, brush);
                }
                1
            }
            _ => dialog(hwnd, msg, w, l),
        }
    }
}

fn label(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        SetDlgItemTextW(hwnd, id, wide(text).as_ptr());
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

pub struct Ui {
    pub main: HWND,
    pub overlay: HWND,
    pub devices: Vec<audio::Device>,
    fonts: [HFONT; 2],
}

impl Ui {
    pub fn create() -> Option<Self> {
        unsafe {
            let app = GetModuleHandleW(null_mut());
            let main = CreateDialogParamW(app, 100 as _, null_mut(), Some(dialog), 0);
            let overlay = CreateDialogParamW(app, 200 as _, null_mut(), Some(banner), 0);
            if main.is_null() || overlay.is_null() {
                for window in [main, overlay] {
                    if !window.is_null() {
                        DestroyWindow(window);
                    }
                }
                return None;
            }
            TASKBAR_CREATED.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated")));
            WTSRegisterSessionNotification(main, NOTIFY_FOR_THIS_SESSION);
            let mut ui = Self {
                main,
                overlay,
                devices: vec![],
                fonts: [null_mut(); 2],
            };
            // Keep the dialog templates ASCII. Windows resource compilers
            // disagree on the source code page when cross-compiling.
            for (id, text) in [
                (103, "Диктовка без интернета"),
                (104, "Подготовка модели…"),
                (105, "&Язык речи"),
                (107, "&Клавиша"),
                (109, "&Микрофон"),
                (111, "Вставлять текст &автоматически"),
                (112, "Запускать при &входе в Windows"),
                (113, "Проверка &диктовки"),
                (116, "Доступ к микрофону"),
                (117, "Выйти"),
                (1, "В трей"),
                (205, "Скопировать"),
                (206, "Закрыть"),
            ] {
                label(if id >= 200 { overlay } else { main }, id, text);
            }
            ui.style();
            ui.choices(LANG, &["Русский", "Английский"]);
            ui.choices(KEY, &KEYS.map(|item| item.0));
            Some(ui)
        }
    }

    pub fn style(&mut self) {
        unsafe {
            let dpi = GetDpiForWindow(self.main) as i32;
            for (n, points) in [19, 10].into_iter().enumerate() {
                let font = CreateFontW(
                    -((points * dpi + 36) / 72),
                    0,
                    0,
                    0,
                    FW_BOLD as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    CLEARTYPE_QUALITY as u32,
                    0,
                    w!("Segoe UI"),
                );
                for (window, id) in [
                    (self.main, 102),
                    (self.main, 104),
                    (self.main, 113),
                    (self.overlay, 202),
                ] {
                    if (id == 102) == (n == 0) {
                        SendDlgItemMessageW(window, id, WM_SETFONT, font as usize, 1);
                    }
                }
                let old = std::mem::replace(&mut self.fonts[n], font);
                if !old.is_null() {
                    DeleteObject(old);
                }
            }
            SendDlgItemMessageW(self.main, 101, STM_SETICON, icon(64 * dpi / 96) as usize, 0);
            SendMessageW(self.main, WM_SETICON, ICON_BIG as usize, icon(32) as isize);
            SendMessageW(
                self.main,
                WM_SETICON,
                ICON_SMALL as usize,
                icon(16) as isize,
            );
        }
    }

    pub fn show(&self) {
        unsafe {
            ShowWindow(self.main, SW_RESTORE);
            SetForegroundWindow(self.main);
            SetFocus(GetDlgItem(self.main, TEST));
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

    pub fn status(&self, text: &str) {
        label(self.main, 104, text);
    }

    fn choices(&self, id: i32, items: &[&str]) {
        unsafe {
            SendDlgItemMessageW(self.main, id, CB_RESETCONTENT, 0, 0);
            for item in items {
                SendDlgItemMessageW(self.main, id, CB_ADDSTRING, 0, wide(item).as_ptr() as isize);
            }
        }
    }

    pub fn refresh_devices(&mut self, selected: &str) {
        let mut inputs = audio::devices().unwrap_or_default();
        inputs.insert(
            0,
            audio::Device {
                id: String::new(),
                name: "По умолчанию в Windows".into(),
            },
        );
        let index = inputs
            .iter()
            .position(|d| d.id == selected)
            .unwrap_or_else(|| {
                inputs.push(audio::Device {
                    id: selected.into(),
                    name: "Микрофон отключён".into(),
                });
                inputs.len() - 1
            });
        let names: Vec<_> = inputs.iter().map(|d| d.name.as_str()).collect();
        self.choices(MIC, &names);
        self.select(MIC, index);
        self.devices = inputs;
    }

    pub fn select(&self, id: i32, index: usize) {
        unsafe {
            SendDlgItemMessageW(self.main, id, CB_SETCURSEL, index, 0);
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
        unsafe {
            CheckDlgButton(self.main, id, u32::from(checked));
        }
    }

    pub fn checked(&self, id: i32) -> bool {
        unsafe { IsDlgButtonChecked(self.main, id) == BST_CHECKED }
    }

    pub fn settings(&self, prefs: &Settings) {
        self.select(LANG, prefs.language);
        self.select(KEY, prefs.key);
        self.check(AUTO, prefs.automatic);
        let key = KEYS[prefs.key].0;
        label(
            self.main,
            114,
            &format!("Поставь курсор в поле, зажми {key} и говори. Esc отменяет запись."),
        );
    }

    pub fn busy(&self, busy: bool) {
        for id in [LANG, KEY, MIC, AUTO, STARTUP, PRIVACY, IDOK] {
            unsafe {
                EnableWindow(GetDlgItem(self.main, id), (!busy).into());
            }
        }
    }

    pub fn level(&self, level: u8) {
        unsafe {
            let item = GetDlgItem(self.overlay, 201);
            SetWindowLongPtrW(item, GWLP_USERDATA, level as isize);
            InvalidateRect(item, null_mut(), 0);
        }
    }

    pub fn draft(&self, text: &str) {
        label(self.overlay, 204, suffix(text, 120));
    }

    pub fn heading(&self, text: &str) {
        label(self.overlay, 202, text);
        self.status(text);
    }

    pub fn present(&self, title: &str, detail: &str, lang: usize, copy: bool) {
        self.heading(title);
        self.draft(detail);
        self.level(0);
        label(self.overlay, 203, &LANGUAGES[lang].to_uppercase());
        unsafe {
            for id in [COPY, DISMISS] {
                ShowWindow(
                    GetDlgItem(self.overlay, id),
                    if copy { SW_SHOWNA } else { SW_HIDE },
                );
            }
            let screen = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST);
            let mut monitor = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            GetMonitorInfoW(screen, &mut monitor);
            let work = monitor.rcWork;
            let mut rect = RECT {
                right: 278,
                bottom: if copy { 92 } else { 68 },
                ..Default::default()
            };
            MapDialogRect(self.overlay, &mut rect);
            let x = (work.left + work.right - rect.right) / 2;
            let y = work.bottom - rect.bottom - 24;
            let radius = GetDpiForWindow(self.overlay) as i32 / 4;
            let region = CreateRoundRectRgn(0, 0, rect.right + 1, rect.bottom + 1, radius, radius);
            if SetWindowRgn(self.overlay, region, 1) == 0 {
                DeleteObject(region);
            }
            SetWindowPos(
                self.overlay,
                HWND_TOPMOST,
                x,
                y,
                rect.right,
                rect.bottom,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
        }
    }

    pub fn hide_overlay(&self) {
        unsafe {
            ShowWindow(self.overlay, SW_HIDE);
        }
        self.draft("");
    }

    pub fn tray(&self, operation: u32, tip: &str) -> bool {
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
        unsafe { Shell_NotifyIconW(operation, &info) != 0 }
    }

    pub fn menu(&self, lang: usize) -> i32 {
        unsafe {
            let menu = CreatePopupMenu();
            AppendMenuW(menu, MF_STRING, SHOW as usize, w!("Настройки DickTator…"));
            AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
            for (i, (id, name)) in [(RUSSIAN, "Русский"), (ENGLISH, "Английский")]
                .iter()
                .enumerate()
            {
                let flags = if lang == i { MF_CHECKED } else { MF_STRING };
                AppendMenuW(menu, flags, *id as usize, wide(name).as_ptr());
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, null_mut());
            AppendMenuW(menu, MF_STRING, QUIT as usize, w!("Завершить DickTator"));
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
        self.tray(NIM_DELETE, "");
        unsafe {
            WTSUnRegisterSessionNotification(self.main);
            DestroyWindow(self.overlay);
            DestroyWindow(self.main);
            for font in self.fonts {
                DeleteObject(font);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resources_and_russian_labels_are_available_without_a_microphone() {
        let ui = Ui::create().expect("both dialog resources");
        let mut label = [0u16; 64];
        unsafe {
            let count = GetDlgItemTextW(ui.main, 103, label.as_mut_ptr(), label.len() as i32);
            assert_eq!(
                String::from_utf16_lossy(&label[..count as usize]),
                "Диктовка без интернета"
            );
            assert!(!GetDlgItem(ui.overlay, COPY).is_null());
            assert!(!icon(32).is_null());
            assert_eq!(IsWindowVisible(ui.overlay), 0);
        }
        ui.select(LANG, 1);
        assert_eq!(ui.selection(LANG), Some(1));
        ui.busy(true);
        assert_eq!(unsafe { IsWindowEnabled(GetDlgItem(ui.main, KEY)) }, 0);
        ui.busy(false);
        assert_ne!(unsafe { IsWindowEnabled(GetDlgItem(ui.main, KEY)) }, 0);
    }
}

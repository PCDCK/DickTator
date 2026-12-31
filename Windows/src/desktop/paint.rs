//! Lightweight presentation for the native controls. The button procedure
//! still owns focus, tab order, radio groups, accessibility and activation.
//! In high contrast mode the system also draws the buttons and combo boxes.
mod timeline;
use super::{
    layout::{self, *},
    wide,
};
use std::{cell::Cell, ptr::null_mut};
pub(crate) use timeline::update_waveform;
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::Registry::*,
        UI::{
            Accessibility::*,
            Controls::*,
            Input::KeyboardAndMouse::*,
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const fn rgb(color: u32) -> u32 {
    color.swap_bytes() >> 8
}

pub const PLUM: u32 = rgb(0x241d37);
pub const SEA: u32 = rgb(0x72f3d6);
pub const PINK: u32 = rgb(0xff93af);
pub const WHITE: u32 = rgb(0xffffff);

#[derive(Clone, Copy)]
struct Colors {
    surface: u32,
    field: u32,
    rail: u32,
    line: u32,
    ink: u32,
    dim: u32,
    accent: u32,
    on_accent: u32,
    mint: u32,
    selected: u32,
    warning: u32,
    contrast: bool,
}

impl Colors {
    fn load(hwnd: HWND) -> Self {
        let mut light = 1u32;
        let mut size = 4;
        let mut hc = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                w!("AppsUseLightTheme"),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&raw mut light).cast(),
                &mut size,
            );
            SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.cbSize, (&raw mut hc).cast(), 0);
            let high = hc.dwFlags & HCF_HIGHCONTRASTON != 0;
            let dark = i32::from(light == 0 && !high);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const dark).cast(),
                4,
            );
            if high {
                let ink = GetSysColor(COLOR_WINDOWTEXT);
                let bg = GetSysColor(COLOR_WINDOW);
                return Self {
                    surface: bg,
                    field: bg,
                    rail: bg,
                    line: ink,
                    ink,
                    dim: ink,
                    accent: GetSysColor(COLOR_HIGHLIGHT),
                    on_accent: GetSysColor(COLOR_HIGHLIGHTTEXT),
                    mint: ink,
                    selected: bg,
                    warning: ink,
                    contrast: true,
                };
            }
        }
        if light == 0 {
            Self {
                surface: rgb(0x201d2e),
                field: rgb(0x151321),
                rail: rgb(0x191625),
                line: rgb(0x3c374d),
                ink: rgb(0xfcfaff),
                dim: rgb(0xcbc6d9),
                accent: rgb(0xff8da8),
                on_accent: rgb(0x211933),
                mint: rgb(0x70ffde),
                selected: rgb(0x442939),
                warning: rgb(0xffd08c),
                contrast: false,
            }
        } else {
            Self {
                surface: rgb(0xfbfafe),
                field: WHITE,
                rail: rgb(0xf0edf6),
                line: rgb(0xe0dce9),
                ink: rgb(0x211933),
                dim: rgb(0x60596f),
                accent: rgb(0xb51451),
                on_accent: WHITE,
                mint: rgb(0x006858),
                selected: rgb(0xfce0eb),
                warning: rgb(0x934400),
                contrast: false,
            }
        }
    }
    fn background(self, id: i32) -> u32 {
        match id {
            1 | 101..=103 | 117 | RECORD..=DICTATION => self.rail,
            ACTIVITY..=PAUSE | CAP_PAUSE..=CAP_CLOSE | 205 | 206 => PLUM,
            107..=112
            | 115
            | INPUT..=LAST_REMOVE
            | PLAY..=RESET_QUERY
            | BACK_FIVE..=FORWARD_FIVE
            | FIND
            | LOCATE
            | HEADER..=RESULT
            | EMPTY
            | TYPED
            | SAVE_WAV
            | EDIT..=ORIGINAL_LABEL
            | TRANS_LABEL
            | EDIT_INFO..=SUGGEST
            | PAGE_RANGE
            | GAIN..=LAST_MUTE => self.field,
            _ => self.surface,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Signal {
    pub levels: [u8; 3],
    pub wave: [u8; 80],
    pub active: i32,
    pub paused: bool,
    pub confirmed: bool,
}

impl Default for Signal {
    fn default() -> Self {
        Self {
            levels: [0; 3],
            wave: [0; 80],
            active: 0,
            paused: false,
            confirmed: false,
        }
    }
}

thread_local! {
    static THEME: Cell<Option<Colors>> = const { Cell::new(None) };
    static SIGNAL: Cell<Signal> = Cell::new(Signal::default());
    static HOVER: Cell<HWND> = const { Cell::new(null_mut()) };
}

fn colors() -> Colors {
    THEME.get().unwrap_or_else(|| Colors::load(null_mut()))
}

pub fn transcript_colors() -> [u32; 6] {
    let p = colors();
    [
        p.field,
        p.ink,
        p.dim,
        if p.contrast { p.ink } else { p.accent },
        p.mint,
        if p.contrast {
            p.ink
        } else {
            timeline::color(2)
        },
    ]
}

pub fn timestamp_colors(track: usize, current: bool) -> (u32, u32) {
    let p = colors();
    if current {
        let fill = if p.contrast {
            p.accent
        } else {
            timeline::color(track)
        };
        (p.on_accent, fill)
    } else {
        (
            if p.contrast {
                p.ink
            } else {
                timeline::color(track)
            },
            p.field,
        )
    }
}

pub fn update_signal(hwnd: HWND, signal: Signal) {
    let old = SIGNAL.replace(signal);
    unsafe {
        for id in [WAVE, METER, METER + 1, LAST_METER] {
            let control = GetDlgItem(hwnd, id);
            if !control.is_null() && IsWindowVisible(control) != 0 {
                InvalidateRect(control, null_mut(), 0);
            }
        }
        if old.active != signal.active || old.paused != signal.paused {
            for id in RECORD..=DICTATION {
                InvalidateRect(GetDlgItem(hwnd, id), null_mut(), 0);
            }
            InvalidateRect(hwnd, null_mut(), 0);
        }
        if old.confirmed != signal.confirmed {
            InvalidateRect(GetDlgItem(hwnd, MESSAGE), null_mut(), 0);
        }
    }
}

pub fn control_color(dc: HDC, child: HWND, list: bool) -> isize {
    unsafe {
        let id = GetDlgCtrlID(child);
        let p = colors();
        let bg = if list { p.field } else { p.background(id) };
        SetBkColor(dc, bg);
        SetDCBrushColor(dc, bg);
        SetTextColor(
            dc,
            match id {
                103 | 104 | TRANS_LABEL => p.mint,
                114 | 119 | 120 | SUBTITLE | EMPTY | PROGRESS | MIX_INFO | MATCHES | FIND
                | ORIGINAL_LABEL | EDIT_INFO => p.dim,
                EDIT_COUNT => p.accent,
                ACTIVITY | CLOCK => WHITE,
                MESSAGE if SIGNAL.get().confirmed => p.mint,
                MESSAGE => p.warning,
                _ => p.ink,
            },
        );
        GetStockObject(DC_BRUSH) as isize
    }
}

struct Canvas(HDC);
impl Canvas {
    fn fill(&self, rect: RECT, color: u32) {
        unsafe {
            SetDCBrushColor(self.0, color);
            FillRect(self.0, &rect, GetStockObject(DC_BRUSH));
        }
    }
    fn round(&self, rect: RECT, radius: i32, fill: u32, line: u32) {
        unsafe {
            let old_pen = SelectObject(self.0, GetStockObject(DC_PEN));
            let old_brush = SelectObject(self.0, GetStockObject(DC_BRUSH));
            SetDCPenColor(self.0, line);
            SetDCBrushColor(self.0, fill);
            RoundRect(
                self.0,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                radius * 2,
                radius * 2,
            );
            SelectObject(self.0, old_pen);
            SelectObject(self.0, old_brush);
        }
    }
    fn dot(&self, x: i32, y: i32, r: i32, color: u32) {
        self.round(
            RECT {
                left: x - r,
                top: y - r,
                right: x + r,
                bottom: y + r,
            },
            r,
            color,
            color,
        );
    }
    fn glyph(&self, id: i32, x: i32, y: i32, color: u32) {
        let g = layout::get();
        let v = |n| g.v(n);
        unsafe {
            let pen = CreatePen(PS_SOLID, v(2).max(1), color);
            let old = SelectObject(self.0, pen);
            let brush = SelectObject(self.0, GetStockObject(HOLLOW_BRUSH));
            let path = |points: &[(i32, i32)]| {
                for (i, &(a, b)) in points.iter().enumerate() {
                    if i == 0 {
                        MoveToEx(self.0, x + v(a), y + v(b), null_mut());
                    } else {
                        LineTo(self.0, x + v(a), y + v(b));
                    }
                }
            };
            let rect = |a, b, c, d| {
                RoundRect(self.0, x + v(a), y + v(b), x + v(c), y + v(d), v(4), v(4));
            };
            match id {
                EXPAND if g.screen.expanded => {
                    path(&[(-7, -2), (-2, -2), (-2, -7)]);
                    path(&[(7, 2), (2, 2), (2, 7)]);
                    path(&[(-7, -7), (-2, -2)]);
                    path(&[(7, 7), (2, 2)]);
                }
                EXPAND => {
                    path(&[(-7, -2), (-7, -7), (-2, -7)]);
                    path(&[(7, 2), (7, 7), (2, 7)]);
                    path(&[(-7, -7), (-2, -2)]);
                    path(&[(7, 7), (2, 2)]);
                }
                RECORD => {
                    for (i, h) in [2, 5, 8, 4, 2].into_iter().enumerate() {
                        let a = i as i32 * 4 - 8;
                        path(&[(a, -h), (a, h)]);
                    }
                }
                LIVE => {
                    rect(-9, -7, 10, 6);
                    path(&[(-5, -2), (-1, -2)]);
                    path(&[(2, -2), (6, -2)]);
                    path(&[(-5, 2), (5, 2)]);
                    path(&[(-5, 5), (-5, 9), (-1, 5)]);
                }
                FILE => {
                    path(&[(-6, -8), (2, -8), (7, -3), (7, 8), (-6, 8), (-6, -8)]);
                    path(&[(2, -8), (2, -3), (7, -3)]);
                    path(&[(-3, 1), (4, 1)]);
                    path(&[(-3, 5), (4, 5)]);
                }
                FOLDER => {
                    path(&[
                        (-7, -6),
                        (-2, -6),
                        (0, -4),
                        (7, -4),
                        (7, 5),
                        (-7, 5),
                        (-7, -6),
                    ]);
                    path(&[(-7, -1), (7, -1)]);
                }
                TEXT => {
                    path(&[(-8, -4), (7, -4), (3, -8)]);
                    path(&[(8, 4), (-7, 4), (-3, 8)]);
                }
                DICTATION | INPUT | 109 => {
                    rect(-3, -9, 4, 3);
                    path(&[(-7, -1), (-7, 2), (-3, 6), (3, 6), (7, 2), (7, -1)]);
                    path(&[(0, 6), (0, 9)]);
                }
                SWAP => {
                    path(&[(-7, -3), (7, -3), (4, -6)]);
                    path(&[(7, 3), (-7, 3), (-4, 6)]);
                }
                CAP_PAUSE if SIGNAL.get().paused => {
                    path(&[(-4, -6), (5, 0), (-4, 6), (-4, -6)]);
                }
                CAP_PAUSE => {
                    path(&[(-3, -6), (-3, 6)]);
                    path(&[(3, -6), (3, 6)]);
                }
                CAP_STOP => {
                    rect(-5, -5, 6, 6);
                }
                CAP_CLOSE => {
                    path(&[(-4, -4), (4, 4)]);
                    path(&[(4, -4), (-4, 4)]);
                }
                108 | 110 => {
                    path(&[(-4, -2), (0, 2), (4, -2)]);
                }
                FIRST_APP | SECOND_APP | 107 => {
                    rect(-8, -6, 9, 7);
                    path(&[(-8, -2), (8, -2)]);
                }
                103 => {
                    rect(-6, -1, 7, 8);
                    path(&[(-4, -1), (-4, -5), (-2, -7), (2, -7), (4, -5), (4, -1)]);
                }
                1 => {
                    path(&[(-8, 3), (-8, 7), (8, 7), (8, 3)]);
                    path(&[(0, -8), (0, 3)]);
                    path(&[(-4, -1), (0, 3), (4, -1)]);
                }
                117 => {
                    path(&[(-5, -5), (5, 5)]);
                    path(&[(-5, 5), (5, -5)]);
                }
                _ => {}
            }
            SelectObject(self.0, brush);
            SelectObject(self.0, old);
            DeleteObject(pen);
        }
    }
}

pub fn background(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let canvas = Canvas(dc);
        let p = colors();
        let g = layout::get();
        let t = g.screen;
        let v = |n| g.v(n);
        let x = LEFT;
        let w = g.width();
        let card = |y, h| canvas.round(g.rect(x, y, w, h), v(14), p.field, p.line);
        canvas.fill(ps.rcPaint, p.surface);
        canvas.fill(g.rect(0, 0, RAIL, g.height), p.rail);
        canvas.fill(g.rect(RAIL, 0, 1, g.height), p.line);
        for y in [285, g.height - 88] {
            canvas.fill(g.rect(23, y, RAIL - 46, 1), p.line);
        }
        canvas.glyph(103, v(27), v(g.height - 112), p.mint);
        match t.page {
            DICTATION => {
                card(93, 216);
                for y in [147, 201, 254] {
                    canvas.fill(g.rect(x + 19, y, w - 38, 1), p.line);
                }
                canvas.glyph(107, v(x + 27), v(120), p.accent);
                canvas.glyph(109, v(x + 27), v(174), p.accent);
                let focused = GetFocus() == GetDlgItem(hwnd, 115);
                canvas.round(
                    g.rect(x, 410, w, g.height - 514),
                    v(13),
                    p.field,
                    if focused { p.accent } else { p.line },
                );
            }
            RECORD | LIVE if !t.expanded => {
                let signal = SIGNAL.get();
                canvas.round(g.rect(x, 92, w, 99), v(16), PLUM, PLUM);
                let color = if t.running && !signal.paused {
                    PINK
                } else {
                    SEA
                };
                canvas.dot(v(x + 25), v(118), v(4), color);
                card(236, g.rows() * 49 + 2);
                for i in 0..g.rows() {
                    if i > 0 {
                        canvas.fill(g.rect(x + 45, 236 + i * 49, w - 46, 1), p.line);
                    }
                    canvas.glyph(INPUT + i, v(x + 24), v(260 + i * 49), p.accent);
                }
            }
            TEXT => card(141, g.typed_height()),
            _ => {}
        }
        if t.page != DICTATION {
            card(g.result_y(), g.height - g.result_y() - 24);
            canvas.fill(g.rect(x + 1, g.result_y() + 46, w - 2, 1), p.line);
            if t.editing {
                for id in [ORIGINAL, TRANS] {
                    if let Some((left, top, width, height)) = g.position(id) {
                        canvas.round(
                            g.rect(left - 11, top - 8, width + 22, height + 16),
                            v(9),
                            p.surface,
                            if GetFocus() == GetDlgItem(hwnd, id) {
                                p.accent
                            } else {
                                p.line
                            },
                        );
                    }
                }
                canvas.fill(g.rect(x + 1, g.height - 83, w - 2, 1), p.line);
            } else if t.expanded {
                canvas.round(
                    g.rect(x + 80, g.result_y() + 52, w - 389, 30),
                    v(7),
                    p.field,
                    p.line,
                );
                canvas.fill(g.rect(x + 1, g.result_y() + 88, w - 2, 1), p.line);
            }
            if t.review {
                let offset = if t.expanded && !t.editing { 130 } else { 88 };
                if t.overview() > 0 {
                    canvas.round(
                        g.rect(x + 16, g.result_y() + 130, w - 32, t.overview() - 11),
                        v(9),
                        p.surface,
                        p.surface,
                    );
                }
                canvas.fill(
                    g.rect(x + 1, g.result_y() + offset + t.overview(), w - 2, 1),
                    p.line,
                );
            }
        }
        EndPaint(hwnd, &ps);
    }
}

// Composite the original transparent icon on the actual rail. SS_ICON
// otherwise draws an opaque system-colored tile on some Windows themes.
pub fn logo(draw: &DRAWITEMSTRUCT, icon: HICON) {
    let area = draw.rcItem;
    Canvas(draw.hDC).fill(area, colors().rail);
    unsafe {
        DrawIconEx(
            draw.hDC,
            area.left,
            area.top,
            icon,
            area.right - area.left,
            area.bottom - area.top,
            0,
            null_mut(),
            DI_NORMAL,
        );
    }
}

pub fn meter(draw: &DRAWITEMSTRUCT) {
    let canvas = Canvas(draw.hDC);
    let g = layout::get();
    let id = draw.CtlID as i32;
    let p = colors();
    let signal = SIGNAL.get();
    let height = draw.rcItem.bottom;
    let width = draw.rcItem.right;
    canvas.fill(draw.rcItem, p.background(id));
    if id == WAVE {
        let count = (width / g.v(5).max(1)).clamp(1, 80);
        for i in 0..count {
            let n = signal.wave[(80 - count + i) as usize] as i32;
            let h = (n * (height - 4) / 100).max(g.v(3));
            let color = if n > 80 {
                PINK
            } else if n > 0 {
                SEA
            } else {
                rgb(0x47716e)
            };
            let left = (i * width + width / 2) / count;
            let top = (height - h) / 2;
            canvas.round(
                RECT {
                    left,
                    top,
                    right: left + g.v(3),
                    bottom: top + h,
                },
                g.v(2),
                color,
                color,
            );
        }
    } else if (METER..=LAST_METER).contains(&id) {
        let value = signal.levels[(id - METER) as usize];
        for i in 0..16 {
            let color = if i * 6 >= value as i32 {
                p.line
            } else if i < 13 {
                p.mint
            } else {
                p.accent
            };
            let left = (i * width + width / 2) / 16;
            canvas.round(
                RECT {
                    left,
                    top: g.v(5),
                    right: left + g.v(4),
                    bottom: height - g.v(5),
                },
                g.v(2),
                color,
                color,
            );
        }
    }
}

fn in_rail(id: i32) -> bool {
    (RECORD..=DICTATION).contains(&id) || id == 1 || id == 117
}
fn combo(id: i32) -> bool {
    matches!(
        id,
        108 | 110 | INPUT..=SECOND_APP | SOLO | AUDIO_STREAM | PAGE_RANGE
    )
}
fn button(id: i32) -> bool {
    matches!(id,
        1 | 111 | 112 | 116..=118 | 302 | 303 | RECORD..=DICTATION | FOLDER | START | PAUSE
        | REFRESH | ADD | FIRST_LANG..=FLOAT | COPY_ORIGINAL..=CLEAR_RESULT | CHOOSE | GAIN..=LAST_MUTE
        | SOURCE_RU..=SWAP | AUTO_LANGUAGE | CLEAR_TYPED | PLAY | EXPAND | RESET_QUERY | LOCATE
        | BACK_FIVE..=LAST_WAVE
        | EDIT | PREVIOUS | NEXT | REPLAY | RESET_PHRASE | DISCARD | SAVE_COPY | SUGGEST | SAVE_WAV | WAV_FOLDER
    )
}

// Let the native trackbar own keyboard input, accessibility and hit testing.
// Only replace its paint pass when Windows high contrast is off.
fn draw_seek(hwnd: HWND, dc: HDC) {
    let p = colors();
    let g = layout::get();
    let canvas = Canvas(dc);
    let mut area = RECT::default();
    let mut thumb = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut area);
        if timeline::draw(hwnd, dc, area) {
            return;
        }
        SendMessageW(hwnd, TBM_GETTHUMBRECT, 0, (&raw mut thumb) as isize);
        canvas.fill(area, p.field);
        let x = (thumb.left + thumb.right) / 2;
        let y = (thumb.top + thumb.bottom) / 2;
        let half = g.v(2);
        let mut rail = RECT {
            left: g.v(9),
            top: y - half,
            right: area.right - g.v(9),
            bottom: y + half,
        };
        canvas.round(rail, half, p.line, p.line);
        if x > rail.left {
            rail.right = x;
            canvas.round(rail, half, p.accent, p.accent);
        }
        let active = GetCapture() == hwnd || HOVER.get() == hwnd;
        canvas.dot(x, y, g.v(if active { 7 } else { 6 }), p.accent);
        if GetFocus() == hwnd {
            DrawFocusRect(dc, &area);
        }
    }
}

fn draw_control(hwnd: HWND, dc: HDC, id: i32) {
    let p = colors();
    let g = layout::get();
    let v = |n| g.v(n);
    let canvas = Canvas(dc);
    let signal = SIGNAL.get();
    let mut area = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut area);
        let saved = SaveDC(dc);
        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
        if font != 0 {
            SelectObject(dc, font as _);
        }
        let bg = p.background(id);
        let enabled = IsWindowEnabled(hwnd) != 0;
        let focused = GetFocus() == hwnd;
        let hover = HOVER.get() == hwnd && enabled;
        let is_combo = combo(id);
        let pressed = !is_combo && SendMessageW(hwnd, BM_GETSTATE, 0, 0) as u32 & BST_PUSHED != 0;
        let checked = !is_combo && SendMessageW(hwnd, BM_GETCHECK, 0, 0) as u32 == BST_CHECKED;
        let mut text = vec![0u16; 512];
        let len = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as _);
        let mut flags = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_CENTER | DT_NOPREFIX;
        let mut color = if enabled { p.accent } else { p.dim };
        let mut bounds = area;
        canvas.fill(area, bg);
        if (FIRST_WAVE..=LAST_WAVE).contains(&id) {
            let (tint, solo) = timeline::indicator(id);
            color = if enabled { tint } else { p.dim };
            if hover || pressed {
                canvas.round(area, v(6), p.line, p.line);
            }
            canvas.dot(v(9), area.bottom / 2, v(4), color);
            if solo {
                canvas.dot(v(9), area.bottom / 2, v(2), bg);
            }
            flags &= !DT_CENTER;
            bounds.left += v(20);
            bounds.right -= v(3);
        } else if in_rail(id) {
            let chosen = id == g.screen.page;
            if chosen || hover || pressed {
                let shade = if chosen || pressed {
                    p.selected
                } else {
                    p.line
                };
                canvas.round(area, v(10), shade, shade);
            }
            if !chosen {
                color = if matches!(id, 1 | 117) { p.dim } else { p.ink };
            }
            canvas.glyph(id, v(24), area.bottom / 2, color);
            if id == signal.active {
                canvas.dot(area.right - v(13), area.bottom / 2, v(4), p.accent);
            }
            bounds.left += v(45);
            flags &= !DT_CENTER;
        } else if id == EXPAND {
            if hover || pressed {
                canvas.round(area, v(6), p.selected, p.selected);
            }
            canvas.glyph(id, area.right / 2, area.bottom / 2, color);
        } else if is_combo {
            color = if enabled { p.ink } else { p.dim };
            let fill = if hover { p.rail } else { p.field };
            canvas.round(area, v(6), fill, if focused { p.accent } else { fill });
            bounds.left += v(8);
            bounds.right -= v(24);
            flags &= !DT_CENTER;
            if enabled {
                canvas.glyph(108, area.right - v(14), area.bottom / 2, p.dim);
            }
        } else if (CAP_PAUSE..=CAP_CLOSE).contains(&id) {
            let fill = if hover { rgb(0x56456a) } else { rgb(0x3e3450) };
            canvas.round(area, v(10), fill, fill);
            canvas.glyph(
                id,
                area.right / 2,
                area.bottom / 2,
                if id == CAP_STOP { PINK } else { WHITE },
            );
        } else if id == 205 || id == 206 {
            let fill = if id == 205 { PINK } else { rgb(0x534766) };
            color = if id == 205 { PLUM } else { WHITE };
            canvas.round(area, v(8), fill, if hover { WHITE } else { fill });
        } else if (GAIN..=LAST_MUTE).contains(&id) {
            let fill = if checked { p.selected } else { p.rail };
            color = if !enabled {
                p.dim
            } else if checked {
                p.accent
            } else if id >= MUTE {
                p.mint
            } else {
                p.ink
            };
            canvas.round(area, v(7), fill, if hover { p.accent } else { fill });
            if id < MUTE {
                bounds.right -= v(13);
                canvas.glyph(108, area.right - v(13), area.bottom / 2, p.dim);
            }
        } else if matches!(id, 111 | 112 | TRANSLATE | FLOAT | AUTO_LANGUAGE) {
            let accent = if checked { p.accent } else { p.dim };
            let y = area.bottom / 2;
            let end = area.right - v(5);
            let track = RECT {
                left: end - v(37),
                right: end,
                top: y - v(10),
                bottom: y + v(10),
            };
            canvas.round(track, v(10), accent, accent);
            canvas.dot(
                end - v(if checked { 10 } else { 27 }),
                y,
                v(7),
                if checked { p.on_accent } else { bg },
            );
            bounds.left += v(3);
            bounds.right = track.left - v(6);
            flags &= !DT_CENTER;
            color = if hover {
                p.accent
            } else if enabled {
                p.ink
            } else {
                p.dim
            };
        } else if matches!(
            id,
            302 | 303 | FIRST_LANG..=LAST_LANG | SOURCE_RU | SOURCE_EN
        ) {
            let fill = if checked { p.accent } else { p.rail };
            canvas.round(area, v(7), fill, if hover { p.accent } else { fill });
            color = if checked { p.on_accent } else { p.dim };
        } else if id == START || id == PAUSE {
            let shade = if id == PAUSE {
                rgb(0x554d67)
            } else if pressed {
                rgb(0xeb739c)
            } else if hover {
                rgb(0xffb7cb)
            } else {
                PINK
            };
            canvas.round(area, v(if id == PAUSE { 20 } else { 11 }), shade, shade);
            color = if id == PAUSE { WHITE } else { PLUM };
            if id == START {
                let start = v(17);
                let mid = area.bottom / 2;
                if g.screen.running {
                    canvas.round(
                        RECT {
                            left: start,
                            right: start + v(12),
                            top: mid - v(6),
                            bottom: mid + v(6),
                        },
                        v(2),
                        color,
                        color,
                    );
                } else {
                    canvas.dot(start + v(6), mid, v(7), color);
                    canvas.dot(start + v(6), mid, v(3), shade);
                }
                bounds.left += v(23);
            } else {
                let mid = area.bottom / 2;
                let cx = area.right / 2;
                if signal.paused {
                    for n in 0..v(12) {
                        let h = (v(12) - n) * 2 / 3;
                        canvas.fill(
                            RECT {
                                left: cx - v(4) + n,
                                top: mid - h,
                                right: cx - v(4) + n + 1,
                                bottom: mid + h + 1,
                            },
                            WHITE,
                        );
                    }
                } else {
                    for n in [-5, 2] {
                        canvas.fill(
                            RECT {
                                left: cx + v(n),
                                top: mid - v(7),
                                right: cx + v(n + 3),
                                bottom: mid + v(7),
                            },
                            WHITE,
                        );
                    }
                }
                text[0] = 0;
            }
        } else if id == CHOOSE {
            canvas.round(
                area,
                v(14),
                if hover { p.selected } else { p.field },
                p.accent,
            );
            canvas.glyph(FILE, area.right / 2, v(30), p.accent);
            bounds.left += v(20);
            bounds.right -= v(20);
            bounds.top += v(15);
            let mut detail = area;
            detail.top += v(73);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, p.dim);
            DrawTextW(
                dc,
                wide("WAV, MP3, M4A, MP4, MKV, FLAC, OGG, Opus, WebM, SRT, VTT, .dicktator")
                    .as_ptr(),
                -1,
                &mut detail,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        } else if matches!(
            id,
            PROCESS | PLAY | FOLDER | EXPORT | SWAP | 116 | 118 | SAVE_COPY | DISCARD | SAVE_WAV
        ) {
            let fill = if !enabled {
                p.line
            } else if matches!(id, PROCESS | PLAY | SAVE_COPY) {
                p.accent
            } else if hover || pressed {
                p.selected
            } else {
                bg
            };
            let line = if enabled { p.accent } else { p.line };
            canvas.round(area, v(8), fill, line);
            if id == SWAP || id == FOLDER {
                canvas.glyph(
                    id,
                    v(19),
                    area.bottom / 2,
                    if enabled { p.accent } else { p.dim },
                );
                bounds.left += v(21);
            }
            if matches!(id, PROCESS | PLAY | SAVE_COPY) && enabled {
                color = p.on_accent;
            }
            bounds.left += v(6);
            bounds.right -= v(6);
        } else if hover || pressed {
            canvas.round(area, v(7), p.selected, p.selected);
        }
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, color);
        if pressed {
            OffsetRect(&mut bounds, 0, 1);
        }
        if len > 0 && !matches!(id, PAUSE | EXPAND | CAP_PAUSE..=CAP_CLOSE) {
            DrawTextW(dc, text.as_ptr(), -1, &mut bounds, flags);
        }
        if focused {
            let mut focus = area;
            InflateRect(&mut focus, -v(3), -v(3));
            DrawFocusRect(dc, &focus);
        }
        RestoreDC(dc, saved);
    }
}

unsafe extern "system" fn native_control(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        if !colors().contrast {
            if data as i32 == SEEK && timeline::pointer(hwnd, msg, l) {
                return 0;
            }
            match msg {
                WM_PAINT => {
                    let mut ps = PAINTSTRUCT::default();
                    let dc = BeginPaint(hwnd, &mut ps);
                    if data as i32 == SEEK {
                        draw_seek(hwnd, dc);
                    } else {
                        draw_control(hwnd, dc, data as i32);
                    }
                    EndPaint(hwnd, &ps);
                    return 0;
                }
                WM_ERASEBKGND => return 1,
                WM_MOUSEMOVE if HOVER.get() != hwnd => {
                    HOVER.set(hwnd);
                    let mut tracking = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tracking);
                    InvalidateRect(hwnd, null_mut(), 0);
                }
                WM_MOUSELEAVE => {
                    if HOVER.get() == hwnd {
                        HOVER.set(null_mut());
                    }
                    InvalidateRect(hwnd, null_mut(), 0);
                }
                WM_KILLFOCUS | WM_SETFOCUS | WM_SETTEXT | WM_ENABLE | WM_LBUTTONDOWN
                | WM_LBUTTONUP | BM_SETCHECK | BM_SETSTATE | CB_SETCURSEL => {
                    let result = DefSubclassProc(hwnd, msg, w, l);
                    InvalidateRect(hwnd, null_mut(), 0);
                    return result;
                }
                _ => {}
            }
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

const FONTS: [(i32, i32); 9] = [
    (14, 400),
    (14, 600),
    (16, 600),
    (20, 700),
    (27, 700),
    (33, 600),
    (14, 400),
    (17, 400),
    (12, 500),
];

pub struct Fonts([HFONT; FONTS.len()]);
impl Fonts {
    pub fn popup(&self, overlay: HWND, captions: HWND) {
        unsafe {
            for (panel, id, index) in [
                (overlay, 202, 1),
                (overlay, 204, 0),
                (overlay, 205, 1),
                (overlay, 206, 1),
                (captions, 501, 7),
                (captions, 502, 2),
                (captions, CAP_PAUSE, 0),
                (captions, CAP_STOP, 0),
                (captions, CAP_CLOSE, 0),
            ] {
                let item = GetDlgItem(panel, id);
                if matches!(id, 205 | 206 | CAP_PAUSE..=CAP_CLOSE) {
                    SetWindowSubclass(item, Some(native_control), 1, id as usize);
                }
                SendMessageW(item, WM_SETFONT, self.0[index] as usize, 1);
            }
        }
    }
    pub fn apply(window: HWND) -> Self {
        THEME.set(Some(Colors::load(window)));
        let dpi = layout::dpi(window);
        unsafe {
            let fonts = FONTS.map(|(height, weight)| {
                CreateFontW(
                    -scale(height, dpi),
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    CLEARTYPE_QUALITY as u32,
                    0,
                    w!("Segoe UI"),
                )
            });
            let mut child = GetWindow(window, GW_CHILD);
            while !child.is_null() {
                let id = GetDlgCtrlID(child);
                let index = match id {
                    SEEK | FIRST_WAVE..=LAST_WAVE => 8,
                    102 => 3,
                    TITLE => 4,
                    RESULT | TYPED | ORIGINAL | TRANS | 115 => 7,
                    CLOCK => 5,
                    113 | SOURCES | HEADER | CHOOSE => 2,
                    103
                    | 114
                    | 119
                    | 120
                    | LOCATE
                    | SUBTITLE
                    | ACTIVITY
                    | REFRESH
                    | ADD
                    | POSITION
                    | COPY_ORIGINAL..=CLEAR_RESULT
                    | REMOVE..=LAST_REMOVE
                    | GAIN..=MIX_INFO
                    | EDIT_INFO
                    | RESET_PHRASE
                    | PREVIOUS
                    | NEXT
                    | PHRASE
                    | 1
                    | 117
                    | MESSAGE
                    | PROGRESS => 6,
                    RECORD..=DICTATION
                    | 104
                    | 302
                    | 303
                    | START
                    | PROCESS
                    | PLAY
                    | FIRST_LANG..=LAST_LANG
                    | SOURCE_RU..=SOURCE_EN => 1,
                    _ => 0,
                };
                if button(id) || combo(id) || id == SEEK {
                    SetWindowSubclass(child, Some(native_control), 1, id as usize);
                }
                SendMessageW(child, WM_SETFONT, fonts[index] as usize, 0);
                if combo(id) {
                    SendMessageW(child, CB_SETITEMHEIGHT, usize::MAX, scale(23, dpi) as isize);
                    SendMessageW(child, CB_SETITEMHEIGHT, 0, scale(23, dpi) as isize);
                }
                child = GetWindow(child, GW_HWNDNEXT);
            }
            Self(fonts)
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        unsafe {
            for font in self.0 {
                if !font.is_null() {
                    DeleteObject(font);
                }
            }
        }
    }
}

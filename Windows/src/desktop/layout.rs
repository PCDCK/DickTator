//! Native controls are laid out in 96-dpi logical pixels. The same geometry
//! also drives the painted surfaces and the minimum window size.
use std::{cell::Cell, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

pub const RECORD: i32 = 400;
pub const LIVE: i32 = 401;
pub const FILE: i32 = 402;
pub const TEXT: i32 = 403;
pub const DICTATION: i32 = 404;
pub const TITLE: i32 = 410;
pub const SUBTITLE: i32 = 411;
pub const FOLDER: i32 = 412;
pub const ACTIVITY: i32 = 413;
pub const CLOCK: i32 = 414;
pub const WAVE: i32 = 415;
pub const START: i32 = 416;
pub const PAUSE: i32 = 417;
pub const SOURCES: i32 = 420;
pub const REFRESH: i32 = 421;
pub const ADD: i32 = 422;
pub const INPUT: i32 = 423;
pub const FIRST_APP: i32 = 424;
pub const SECOND_APP: i32 = 425;
pub const METER: i32 = 426;
pub const LAST_METER: i32 = 428;
pub const FIRST_LANG: i32 = 430;
pub const LAST_LANG: i32 = 435;
pub const REMOVE: i32 = 436;
pub const LAST_REMOVE: i32 = 438;
pub const TRANSLATE: i32 = 439;
pub const FLOAT: i32 = 440;
pub const PLAY: i32 = 441;
pub const SEEK: i32 = 442;
pub const POSITION: i32 = 443;
pub const SOLO: i32 = 444;
pub const CUE: i32 = 445;
pub const EXPAND: i32 = 446;
pub const QUERY: i32 = 447;
pub const MATCHES: i32 = 448;
pub const RESET_QUERY: i32 = 449;
pub const HEADER: i32 = 450;
pub const COPY_ORIGINAL: i32 = 451;
pub const COPY_TRANSLATED: i32 = 452;
pub const EXPORT: i32 = 453;
pub const CLEAR_RESULT: i32 = 454;
pub const RESULT: i32 = 455;
pub const MESSAGE: i32 = 456;
pub const EMPTY: i32 = 457;
pub const FIND: i32 = 458;
pub const CHOOSE: i32 = 460;
pub const LANGUAGE: i32 = 461;
pub const SOURCE_RU: i32 = 462;
pub const SOURCE_EN: i32 = 463;
pub const PROCESS: i32 = 464;
pub const SWAP: i32 = 465;
pub const TYPED: i32 = 466;
pub const CLEAR_TYPED: i32 = 467;
pub const PROGRESS: i32 = 468;
pub const GAIN: i32 = 469;
pub const LAST_GAIN: i32 = 471;
pub const MUTE: i32 = 472;
pub const LAST_MUTE: i32 = 474;
pub const MIX_INFO: i32 = 475;
pub const AUDIO_LABEL: i32 = 476;
pub const AUDIO_STREAM: i32 = 477;
pub const SAVE_WAV: i32 = 478;
pub const WAV_FOLDER: i32 = 479;
pub const TRAY_STOP: i32 = 480;
pub const TRAY_PAUSE: i32 = 481;
pub const AUTO_LANGUAGE: i32 = 482;
pub const CAP_PAUSE: i32 = 503;
pub const CAP_STOP: i32 = 504;
pub const CAP_CLOSE: i32 = 505;
pub const EDIT: i32 = 510;
pub const EDIT_COUNT: i32 = 511;
pub const PREVIOUS: i32 = 512;
pub const PHRASE: i32 = 513;
pub const NEXT: i32 = 514;
pub const REPLAY: i32 = 515;
pub const SPEAKER: i32 = 516;
pub const RESET_PHRASE: i32 = 517;
pub const ORIGINAL_LABEL: i32 = 518;
pub const ORIGINAL: i32 = 519;
pub const TRANS_LABEL: i32 = 520;
pub const TRANS: i32 = 521;
pub const EDIT_INFO: i32 = 522;
pub const DISCARD: i32 = 523;
pub const SAVE_COPY: i32 = 524;
pub const SUGGEST: i32 = 525;
pub const PAGE_RANGE: i32 = 526;
pub const BACK_FIVE: i32 = 527;
pub const FORWARD_FIVE: i32 = 528;
pub const FIRST_WAVE: i32 = 529;
pub const LAST_WAVE: i32 = 532;
pub const START_SCRUB: i32 = 533;
pub const CANCEL_SCRUB: i32 = 534;
pub const LOCATE: i32 = 535;

pub const RAIL: i32 = 200;
pub const LEFT: i32 = RAIL + 28;
pub const MIN_WIDTH: i32 = 872;
pub const MIN_HEIGHT: i32 = 636;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Screen {
    pub page: i32,
    pub three: bool,
    pub running: bool,
    pub lanes: [bool; 3],
    pub result: bool,
    pub copy: bool,
    pub translation: bool,
    pub export: bool,
    pub review: bool,
    pub wave_rows: i32,
    pub expanded: bool,
    pub editing: bool,
    pub paged: bool,
    pub archive: bool,
    pub file_streams: bool,
    pub multi: bool,
    pub clear: bool,
    pub message: bool,
    pub wav_folder: bool,
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            page: RECORD,
            three: false,
            running: false,
            lanes: [true, false, false],
            result: false,
            copy: false,
            translation: false,
            export: false,
            review: false,
            wave_rows: 0,
            expanded: false,
            editing: false,
            paged: false,
            archive: false,
            file_streams: false,
            multi: false,
            clear: false,
            message: false,
            wav_folder: false,
        }
    }
}

impl Screen {
    pub fn wave_height(self) -> i32 {
        if self.wave_rows > 2 { 25 } else { 32 }
    }

    pub fn overview(self) -> i32 {
        if self.review && self.expanded && !self.editing && self.wave_rows > 0 {
            45 + self.wave_height() * self.wave_rows
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Geometry {
    pub width: i32,
    pub height: i32,
    pub dpi: i32,
    pub screen: Screen,
}

thread_local! {
    static CURRENT: Cell<Geometry> = Cell::new(Geometry::default());
}

pub fn get() -> Geometry {
    CURRENT.get()
}

pub fn scale(n: i32, dpi: i32) -> i32 {
    (n * dpi + 48) / 96
}

pub fn work_area(window: HWND) -> RECT {
    unsafe {
        let screen = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        GetMonitorInfoW(screen, &mut monitor);
        monitor.rcWork
    }
}

pub fn dpi(window: HWND) -> i32 {
    let work = work_area(window);
    let dpi = unsafe { GetDpiForWindow(window) }.max(96) as i32;
    // Leave space for non-client chrome on smaller displays and at high scale.
    dpi.min((work.right - work.left - 18) * 96 / MIN_WIDTH)
        .min((work.bottom - work.top - scale(42, dpi)) * 96 / MIN_HEIGHT)
        .max(60)
}

pub fn frame(window: HWND, w: i32, h: i32) -> (i32, i32) {
    unsafe {
        let d = dpi(window);
        let mut rect = RECT {
            right: scale(w, d),
            bottom: scale(h, d),
            ..Default::default()
        };
        AdjustWindowRectExForDpi(
            &mut rect,
            GetWindowLongW(window, GWL_STYLE) as u32,
            0,
            GetWindowLongW(window, GWL_EXSTYLE) as u32,
            GetDpiForWindow(window),
        );
        (rect.right - rect.left, rect.bottom - rect.top)
    }
}

pub fn center(window: HWND) {
    unsafe {
        let work = work_area(window);
        let (w, h) = frame(window, 990, 704);
        let w = w.min(work.right - work.left);
        let h = h.min(work.bottom - work.top);
        SetWindowPos(
            window,
            null_mut(),
            (work.left + work.right - w) / 2,
            (work.top + work.bottom - h) / 2,
            w,
            h,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
    }
}

impl Geometry {
    pub fn v(self, n: i32) -> i32 {
        scale(n, self.dpi)
    }
    pub fn rect(self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: self.v(x),
            top: self.v(y),
            right: self.v(x + w),
            bottom: self.v(y + h),
        }
    }
    pub fn right(self) -> i32 {
        self.width - 28
    }
    pub fn width(self) -> i32 {
        self.right() - LEFT
    }
    pub fn rows(self) -> i32 {
        if self.screen.three { 3 } else { 2 }
    }
    pub fn typed_height(self) -> i32 {
        (self.height / 3).clamp(140, 308)
    }
    pub fn result_y(self) -> i32 {
        let base = match self.screen.page {
            _ if self.screen.expanded => 92,
            FILE if self.screen.file_streams => 327,
            FILE => 285,
            TEXT => 158 + self.typed_height(),
            _ => 289 + self.rows() * 49,
        };
        base + if self.screen.message { 32 } else { 0 }
    }
    // Returning None hides a control. Never hide/re-show an unchanged input
    // when results update, so caret and keyboard state survive UI refreshes.
    pub fn position(self, id: i32) -> Option<(i32, i32, i32, i32)> {
        let t = self.screen;
        let x = LEFT;
        let r = self.right();
        let w = self.width();
        let h = self.height;
        let stream = matches!(t.page, RECORD | LIVE);
        let result = self.result_y();
        let search = if t.expanded && !t.editing { 42 } else { 0 };
        let overview = t.overview();
        let bar = search + if t.review { 42 } else { 0 } + overview;
        let wav = if t.editing { 0 } else { 105 };
        let solo = if t.multi {
            if w < 700 { 141 } else { 170 }
        } else {
            0
        };
        let bottom = h - 24;
        let editor = result + 55 + bar;
        let section = (bottom - editor - 125) / 2;
        let row = |n: i32| 246 + 49 * n;
        let toggle = row(self.rows()) - 1;
        let group = match id {
            INPUT..=SECOND_APP => id - INPUT,
            METER..=LAST_METER => id - METER,
            FIRST_LANG..=LAST_LANG => (id - FIRST_LANG) / 2,
            REMOVE..=LAST_REMOVE => id - REMOVE,
            GAIN..=LAST_GAIN => id - GAIN,
            MUTE..=LAST_MUTE => id - MUTE,
            _ => 0,
        };
        let lane = stream && group < self.rows();
        let offset = if t.file_streams {
            274
        } else if t.page == FILE {
            232
        } else {
            93
        };
        let show = match id {
            101 => (20, 25, 40, 40),
            102 => (71, 25, 126, 40),
            RECORD..=DICTATION => (
                13,
                92 + (id - RECORD) * 47 + if id == DICTATION { 18 } else { 0 },
                RAIL - 26,
                41,
            ),
            103 => (43, h - 126, RAIL - 50, 29),
            1 => (13, h - 79, RAIL - 26, 31),
            117 => (13, h - 44, RAIL - 26, 31),
            TITLE => (x, 17, w - 184, 38),
            SUBTITLE if t.page != DICTATION => {
                (x, 55, w - if t.page == RECORD { 148 } else { 0 }, 22)
            }
            104 if t.page == DICTATION => (x, 55, w, 22),
            302 | 303 if t.page == DICTATION => (r - 91 + 46 * (id - 302), 24, 43, 29),
            107 | 109 if t.page == DICTATION => (x + 49, 104 + 54 * ((id - 107) / 2), 160, 35),
            108 | 110 if t.page == DICTATION => {
                (x + 226, 104 + 54 * ((id - 108) / 2), w - 247, 215)
            }
            111 | 112 if t.page == DICTATION => (x + 19, 207 + 53 * (id - 111), w - 38, 40),
            113 if t.page == DICTATION => (x, 333, w - 118, 31),
            118 if t.page == DICTATION => (r - 98, 333, 98, 29),
            114 if t.page == DICTATION => (x, 373, w, 26),
            115 if t.page == DICTATION => (x + 15, 423, w - 30, h - 540),
            116 if t.page == DICTATION => (x, h - 75, 200, 33),
            119 | 120 if t.page == DICTATION => (x + 219, h - 80 + (id - 119) * 21, w - 219, 21),
            _ if t.page == DICTATION => return None,
            LOCATE if t.expanded && !t.editing && t.review && t.copy => {
                (x + 6, result + 52, 70, 30)
            }
            EDIT if t.expanded && !t.editing => (r - 93, result + 52, 80, 30),
            EDIT_COUNT if t.editing => (x + 173, result + 6, w - 413, 34),
            PREVIOUS if t.editing => (r - 233, result + 8, 70, 30),
            PHRASE if t.editing => (r - 160, result + 8, 79, 30),
            NEXT if t.editing => (r - 78, result + 8, 65, 30),
            REPLAY if t.editing => (x + 12, editor, 87, 30),
            SPEAKER if t.editing => (x + 108, editor, w - 325, 30),
            RESET_PHRASE if t.editing => (r - 211, editor, 197, 30),
            ORIGINAL_LABEL if t.editing => (x + 17, editor + 34, w - 34, 24),
            TRANS_LABEL if t.editing => (x + 17, editor + 34 + section, w - 236, 24),
            SUGGEST if t.editing => (r - 211, editor + 31 + section, 197, 30),
            ORIGINAL | TRANS if t.editing => (
                x + 28,
                editor + 68 + if id == TRANS { section } else { 0 },
                w - 56,
                section - 48,
            ),
            EDIT_INFO if t.editing => (x + 17, bottom - 84, w - 34, 24),
            DISCARD if t.editing => (r - 286, bottom - 47, 101, 34),
            SAVE_COPY if t.editing => (r - 174, bottom - 47, 158, 34),
            SAVE_WAV if t.review && !t.editing => (r - 112, result + search + 52, 96, 30),
            WAV_FOLDER if t.wav_folder => (r - 153, result - 32, 153, 26),
            PAGE_RANGE if t.paged && !t.editing => (x + 10, result + 8, 178, 250),
            HEADER if t.paged && !t.editing => return None,
            BACK_FIVE | FORWARD_FIVE if overview > 0 => (
                x + 110 + 48 * (id - BACK_FIVE),
                result + search + 52,
                44,
                30,
            ),
            FIRST_WAVE..=LAST_WAVE
                if overview > 0 && t.wave_rows > 1 && id - FIRST_WAVE < t.wave_rows =>
            {
                (
                    x + 23,
                    result + 139 + (id - FIRST_WAVE) * t.wave_height(),
                    103,
                    t.wave_height(),
                )
            }
            _ if t.editing && !matches!(id, MESSAGE | HEADER | PLAY..=SOLO) => return None,
            _ if t.expanded && !(PLAY..=FIND).contains(&id) => return None,
            FOLDER if t.page == RECORD => (r - 144, 28, 144, 32),
            ACTIVITY if stream => (x + 36, 108, 150, 19),
            CLOCK if stream => (x + 21, 127, 161, 46),
            WAVE if stream => (x + 188, 108, w - 392, 66),
            START if stream => (
                r - if t.running { 121 } else { 153 },
                121,
                if t.running { 99 } else { 131 },
                41,
            ),
            PAUSE if stream && t.running => (r - 174, 121, 41, 41),
            SOURCES if stream => (x, 203, 166, 29),
            REFRESH if stream && !t.running => (r - if t.three { 109 } else { 265 }, 203, 109, 29),
            ADD if stream && !t.three && !t.running => (r - 154, 203, 154, 29),
            MIX_INFO if stream && t.running => (r - 135, 203, 135, 29),
            INPUT..=SECOND_APP if lane && t.running => (x + 41, row(group), w - 390, 235),
            INPUT..=SECOND_APP if lane => (x + 41, row(group), w - 372, 235),
            METER..=LAST_METER if lane && t.running => (r - 333, row(group) + 4, 118, 23),
            GAIN..=LAST_GAIN if lane && !t.running && t.lanes[group as usize] => {
                (r - 321, row(group), 72, 29)
            }
            MUTE..=LAST_MUTE if lane && !t.running && t.lanes[group as usize] => {
                (r - 241, row(group), 81, 29)
            }
            GAIN..=LAST_GAIN if lane && t.running && t.lanes[group as usize] => {
                (r - 199, row(group), 101, 29)
            }
            MUTE..=LAST_MUTE if lane && t.running && t.lanes[group as usize] => {
                (r - 90, row(group), 77, 29)
            }
            FIRST_LANG..=LAST_LANG if lane && !t.running && t.lanes[group as usize] => {
                (r - 149 + (id % 2) * 43, row(group), 41, 29)
            }
            REMOVE..=LAST_REMOVE if lane && !t.running && (group != 1 || t.lanes[1]) => {
                (r - 52, row(group), 37, 29)
            }
            TRANSLATE if stream => (x, toggle, 206, 31),
            FLOAT if stream => (x + 232, toggle, 186, 31),
            CHOOSE if t.page == FILE => (x, 92, w, 126),
            AUDIO_LABEL if t.file_streams => (x, 232, 105, 32),
            AUDIO_STREAM if t.file_streams => (x + 113, 232, w - 113, 256),
            LANGUAGE if t.page == FILE && t.archive => (x, offset, w - 304, 34),
            LANGUAGE if t.page == FILE => (x, offset, 85, 34),
            SOURCE_RU | SOURCE_EN if t.page == FILE && !t.archive => {
                (x + 92 + (id - SOURCE_RU) * 43, offset + 3, 41, 29)
            }
            TRANSLATE if t.page == FILE && !t.archive => (x + 190, offset, 124, 34),
            SWAP if t.page == TEXT => (x, offset, 240, 34),
            AUTO_LANGUAGE if t.page == TEXT && !t.running => (x + 254, offset, 104, 34),
            CLEAR_TYPED if t.page == TEXT && !t.running => (r - 238, offset, 90, 34),
            TYPED if t.page == TEXT => (x + 15, 156, w - 30, self.typed_height() - 30),
            PROCESS if !stream => (r - 139, offset, 139, 34),
            PROGRESS if !stream && t.running => (r - 293, offset, 146, 34),
            MESSAGE if t.message => (x, result - 31, w - if t.wav_folder { 164 } else { 0 }, 24),
            HEADER => (x + 16, result + 6, 154, 34),
            COPY_ORIGINAL if t.copy && t.page != TEXT => (r - 417, result + 8, 84, 30),
            COPY_TRANSLATED if t.translation => (r - 332, result + 8, 106, 30),
            EXPORT if t.export => (r - 221, result + 8, 134, 30),
            EXPAND if !t.running && (t.copy || t.review) && t.page != TEXT => {
                (r - 82, result + 8, 33, 30)
            }
            CLEAR_RESULT if t.clear => (r - 44, result + 8, 33, 30),
            FIND if t.expanded && !(t.review && t.copy) => (x + 16, result + 52, 60, 30),
            QUERY if t.expanded => (x + 92, result + 58, w - 413, 21),
            MATCHES if t.expanded => (r - 292, result + 52, 106, 30),
            RESET_QUERY if t.expanded => (r - 183, result + 52, 88, 30),
            PLAY if t.review => (x + 16, result + search + 52, 87, 30),
            POSITION if overview > 0 => (x + 208, result + search + 52, 145, 30),
            POSITION if t.review => (x + 117, result + search + 52, 145, 30),
            SEEK if overview > 0 => {
                let left = if t.wave_rows > 1 { 128 } else { 19 };
                (x + left, result + 131, w - left - 19, overview - 13)
            }
            SEEK if t.review => (
                x + 270,
                result + search + 52,
                w - wav - solo - if t.multi { 299 } else { 287 },
                30,
            ),
            SOLO if t.review && t.multi => (r - 15 - solo - wav, result + search + 52, solo, 224),
            RESULT if t.result => (
                x + 16,
                result + 58 + bar,
                w - 32,
                bottom - result - 71 - bar,
            ),
            EMPTY if !t.result => (
                x + 16,
                result + 49 + bar,
                w - 32,
                bottom - result - 57 - bar,
            ),
            _ => return None,
        };
        Some(show)
    }
}

pub fn apply(window: HWND, screen: Screen, force: bool) {
    unsafe {
        let mut client = RECT::default();
        GetClientRect(window, &mut client);
        let dpi = dpi(window);
        let width = ((client.right * 96 + dpi / 2) / dpi).max(MIN_WIDTH);
        let height = ((client.bottom * 96 + dpi / 2) / dpi).max(MIN_HEIGHT);
        let old = get();
        if !force
            && old.screen == screen
            && old.width == width
            && old.height == height
            && old.dpi == dpi
        {
            return;
        }
        let g = Geometry {
            width,
            height,
            dpi,
            screen,
        };
        CURRENT.set(g);
        let mut item = GetWindow(window, GW_CHILD);
        while !item.is_null() {
            let id = GetDlgCtrlID(item);
            if let Some((x, y, w, h)) = g.position(id) {
                SetWindowPos(
                    item,
                    null_mut(),
                    g.v(x),
                    g.v(y),
                    g.v(w).max(1),
                    g.v(h).max(1),
                    SWP_NOCOPYBITS | SWP_NOZORDER | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                );
                InvalidateRect(item, null_mut(), 0);
            } else if GetWindowLongW(item, GWL_STYLE) as u32 & WS_VISIBLE != 0 {
                ShowWindow(item, SW_HIDE);
            }
            item = GetWindow(item, GW_HWNDNEXT);
        }
        InvalidateRect(window, null_mut(), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_controls_fit_without_overlapping() {
        for (width, height) in [(MIN_WIDTH, MIN_HEIGHT), (990, 704), (1366, 768)] {
            for three in [false, true] {
                for page in RECORD..=DICTATION {
                    for (busy, expanded, editing) in [
                        (false, false, false),
                        (true, false, false),
                        (false, true, false),
                        (false, true, true),
                    ] {
                        let g = Geometry {
                            width,
                            height,
                            dpi: 96,
                            screen: Screen {
                                page,
                                three,
                                message: true,
                                wav_folder: !busy && !editing && matches!(page, RECORD | FILE),
                                running: busy,
                                lanes: [true; 3],
                                result: true,
                                copy: true,
                                translation: true,
                                export: !busy,
                                review: !busy && matches!(page, RECORD | FILE),
                                wave_rows: if three { 4 } else { 2 },
                                multi: true,
                                expanded: expanded && matches!(page, RECORD | LIVE | FILE),
                                editing: editing && matches!(page, RECORD | LIVE | FILE),
                                paged: !busy
                                    && !editing
                                    && three
                                    && matches!(page, RECORD | LIVE | FILE),
                                archive: page == FILE && three,
                                file_streams: page == FILE && !three,
                                clear: !busy,
                            },
                        };
                        let mut rects = Vec::new();
                        for id in 1..=LOCATE {
                            if let Some((x, y, w, h)) = g.position(id) {
                                let h = if matches!(
                                    id,
                                    108 | 110 | INPUT
                                        ..=SECOND_APP | SOLO | AUDIO_STREAM | PAGE_RANGE
                                ) {
                                    30
                                } else {
                                    h
                                };
                                assert!(
                                    w > 0
                                        && h > 0
                                        && x >= 0
                                        && y >= 0
                                        && x + w <= g.width
                                        && y + h <= g.height,
                                    "page={page} id={id} rect={x} {y} {w} {h}"
                                );
                                for &(other, left, top, right, bottom) in &rects {
                                    assert!(
                                        x >= right || x + w <= left || y >= bottom || y + h <= top,
                                        "page={page} busy={busy} controls {other} and {id} overlap"
                                    );
                                }
                                rects.push((id, x, y, x + w, y + h));
                            }
                        }
                    }
                }
            }
        }
    }
}

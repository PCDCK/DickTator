//! Keep a native, keyboard-accessible trackbar. Paint actual levels in its
//! client area and map pointer drags to the same axis as the time labels.
use super::super::{project::timestamp, ui::ACTION};
use super::*;
use dicktator_core::studio::Waveform;
use std::{cell::RefCell, sync::Arc};

#[derive(Default)]
struct Timeline {
    rows: Option<Arc<Waveform>>,
    solo: Option<usize>,
    duration: u64,
}

thread_local! {
    static VIEW: RefCell<Timeline> = RefCell::new(Timeline::default());
    static SCRUB: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn update_waveform(
    window: HWND,
    levels: Option<&Arc<Waveform>>,
    solo: Option<usize>,
    duration: u64,
) {
    let levels = levels.filter(|rows| !rows.is_empty());
    VIEW.replace(Timeline {
        rows: levels.cloned(),
        solo,
        duration,
    });
    unsafe {
        let slider = GetDlgItem(window, SEEK);
        if !slider.is_null() {
            // One second per arrow key, five seconds per page key.
            let step = |ms: u64| (ms * 10_000 / duration.max(1)).clamp(1, 10_000) as isize;
            SendMessageW(slider, TBM_SETLINESIZE, 0, step(1000));
            SendMessageW(slider, TBM_SETPAGESIZE, 0, step(5000));
            InvalidateRect(slider, null_mut(), 0);
        }
    }
}

pub(super) fn color(index: usize) -> u32 {
    let p = colors();
    match index {
        0 => p.accent,
        1 => p.mint,
        2 if p.field == rgb(0x151321) => rgb(0xbba6ff),
        2 => rgb(0x6347b4),
        _ => p.warning,
    }
}

pub(super) fn indicator(id: i32) -> (u32, bool) {
    let index = (id - FIRST_WAVE) as usize;
    VIEW.with_borrow(|view| {
        let on = view.solo.is_none_or(|i| i == index);
        (
            if on { color(index) } else { colors().dim },
            view.solo == Some(index),
        )
    })
}

fn fade(color: u32, bg: u32, amount: u32) -> u32 {
    let mut out = 0;
    for shift in [0, 8, 16] {
        out |= ((((color >> shift) & 255) * amount + ((bg >> shift) & 255) * (100 - amount)) / 100)
            << shift;
    }
    out
}

fn fraction(x: i32, width: i32, pad: i32) -> i32 {
    let span = (width - 2 * pad).max(1);
    ((x - pad).clamp(0, span) * 10_000 + span / 2) / span
}

pub(super) fn pointer(hwnd: HWND, msg: u32, l: LPARAM) -> bool {
    let dragging = SCRUB.get();
    if !dragging && !VIEW.with_borrow(|v| v.rows.is_some()) {
        return false;
    }
    let mut area = RECT::default();
    unsafe {
        let parent = GetParent(hwnd);
        let post = |id| PostMessageW(parent, ACTION, id as usize, 0);
        match msg {
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                SetFocus(hwnd);
                SetCapture(hwnd);
                SCRUB.set(true);
                post(START_SCRUB);
            }
            WM_CAPTURECHANGED | WM_CANCELMODE if dragging => {
                SCRUB.set(false);
                if GetCapture() == hwnd {
                    ReleaseCapture();
                }
                post(CANCEL_SCRUB);
                return false;
            }
            WM_MOUSEMOVE | WM_LBUTTONUP if dragging => {}
            WM_MOUSEMOVE => {
                InvalidateRect(hwnd, null_mut(), 0);
                return false;
            }
            _ => return false,
        }
        GetClientRect(hwnd, &mut area);
        let f = fraction(l as i16 as i32, area.right, layout::get().v(8));
        SendMessageW(hwnd, TBM_SETPOS, 1, f as isize);
        if msg == WM_LBUTTONUP {
            SCRUB.set(false);
            ReleaseCapture();
            post(SEEK | (f << 16));
        }
        InvalidateRect(hwnd, null_mut(), 0);
        true
    }
}

pub(super) fn draw(hwnd: HWND, dc: HDC, area: RECT) -> bool {
    let Some((rows, solo, duration)) =
        VIEW.with_borrow(|view| view.rows.clone().map(|r| (r, view.solo, view.duration)))
    else {
        return false;
    };
    let g = layout::get();
    let full = g.screen.overview() > 0;
    let pad = g.v(8);
    let width = area.right - pad * 2;
    let top = g.v(if full { 8 } else { 1 });
    let height = area.bottom - if full { g.v(32) } else { 2 * top };
    if width <= 0 || height <= 0 {
        return false;
    }
    let p = colors();
    let bg = if full { p.surface } else { p.field };
    unsafe {
        // The cursor moves at playback speed. Render the whole custom pass
        // in memory before copying it into the trackbar, avoiding flicker.
        let memory = CreateCompatibleDC(dc);
        if memory.is_null() {
            return false;
        }
        let bitmap = CreateCompatibleBitmap(dc, area.right, area.bottom);
        if bitmap.is_null() {
            DeleteDC(memory);
            return false;
        }
        let old = SelectObject(memory, bitmap);
        let canvas = Canvas(memory);
        canvas.fill(area, bg);
        let pos = SendMessageW(hwnd, WM_USER, 0, 0).clamp(0, 10_000) as i32;
        let x = pad + (width * pos + 5000) / 10_000;
        let line = |x, y, w, h, c| {
            canvas.fill(
                RECT {
                    left: x,
                    right: x + w,
                    top: y,
                    bottom: y + h,
                },
                c,
            )
        };
        let mut cursor = POINT::default();
        let hover = (GetCapture() == hwnd || HOVER.get() == hwnd)
            && GetCursorPos(&mut cursor) != 0
            && ScreenToClient(hwnd, &mut cursor) != 0;
        if full {
            let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
            if font != 0 {
                SelectObject(memory, font as _);
            }
            SetBkMode(memory, TRANSPARENT as i32);
            SetTextColor(memory, p.dim);
            for i in 0..=4 {
                let tick = pad + width * i / 4;
                line(tick, top, 1, height, p.line);
                let stamp = timestamp(duration.saturating_mul(i as u64) / 4);
                let label = wide(if duration < 3_600_000 {
                    &stamp[3..]
                } else {
                    &stamp
                });
                let half = g.v(if duration < 3_600_000 { 23 } else { 34 });
                let left = (tick - half).clamp(0, (area.right - 2 * half).max(0));
                let mut bounds = RECT {
                    left,
                    right: left + 2 * half,
                    top: top + height,
                    bottom: area.bottom,
                };
                DrawTextW(
                    memory,
                    label.as_ptr(),
                    -1,
                    &mut bounds,
                    DT_CENTER | DT_SINGLELINE | DT_VCENTER,
                );
            }
        }
        let columns = (width / g.v(3).max(1)).max(1);
        let n = rows.len() as i32;
        for (index, levels) in rows.iter().enumerate() {
            if levels.is_empty() {
                continue;
            }
            let center = top + (index as i32 * 2 + 1) * height / (n * 2);
            let muted = solo.is_some_and(|i| i != index);
            let tint = if muted { p.dim } else { color(index) };
            let past = if muted { fade(tint, bg, 55) } else { tint };
            let future = fade(tint, bg, if muted { 37 } else { 74 });
            for i in 0..columns {
                let a = i as usize * levels.len() / columns as usize;
                let b = ((i as usize + 1) * levels.len() / columns as usize).max(a + 1);
                let amplitude = i32::from(*levels[a..b].iter().max().unwrap_or(&0));
                let h =
                    (amplitude * (height / n - g.v(if full { 5 } else { 1 })) / 255).max(g.v(2));
                let left = pad + width * i / columns;
                let w = (pad + width * (i + 1) / columns - left - g.v(1)).max(1);
                line(
                    left,
                    center - h / 2,
                    w,
                    h,
                    if left < x { past } else { future },
                );
            }
        }
        if hover && cursor.x >= pad && cursor.x <= pad + width {
            line(cursor.x, top, 1, height, p.dim);
        }
        line(x - g.v(1), top, g.v(2), height, p.ink);
        canvas.dot(x, top.max(g.v(4)), g.v(3), p.ink);
        if GetFocus() == hwnd {
            DrawFocusRect(memory, &area);
        }
        BitBlt(dc, 0, 0, area.right, area.bottom, memory, 0, 0, SRCCOPY);
        SelectObject(memory, old);
        DeleteObject(bitmap);
        DeleteDC(memory);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_stays_on_the_shared_axis_at_all_scales() {
        for scale in 1..=3 {
            let width = 600 * scale;
            let f = |x| fraction(x, width, 8 * scale);
            assert_eq!(f(-30), 0);
            assert_eq!(f(8 * scale), 0);
            assert_eq!(f(width / 2), 5000);
            assert_eq!(f(width - 8 * scale), 10_000);
            assert_eq!(f(width + 40), 10_000);
        }
    }
}

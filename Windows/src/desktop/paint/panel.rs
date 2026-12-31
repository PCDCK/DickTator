//! A no-activate dictation HUD and a draggable captions panel. The controls
//! keep their native accessibility text. Only the visible end is drawn.
use super::{brush::*, *};
use std::cell::Cell;
use tiny_skia::Pixmap;

thread_local! {
    static LEVELS:Cell<[u8;7]> = const {Cell::new([0;7])};
    static CAPTION:Cell<(Option<[u8;7]>,bool)> = const {Cell::new((None,false))};
}

pub fn reset_signal() {
    CAPTION.set((None, false));
}
pub fn signal(panel: HWND, wave: Option<&[u8; 80]>, record: bool) {
    let last = wave.map(|v| std::array::from_fn(|n| v[73 + n]));
    let current = (last, record);
    if CAPTION.replace(current) != current {
        unsafe {
            InvalidateRect(GetDlgItem(panel, CAP_SIGNAL), null_mut(), 0);
        }
    }
}

pub fn reset() {
    LEVELS.set([0; 7]);
}

pub fn level(overlay: HWND, value: u8) {
    let mut marks = LEVELS.get();
    marks.rotate_left(1);
    marks[6] = value.min(100);
    if LEVELS.replace(marks) != marks {
        unsafe {
            InvalidateRect(GetDlgItem(overlay, 201), null_mut(), 0);
        }
    }
}

fn fit(dc: HDC, text: &[u16], width: i32) -> usize {
    unsafe {
        let mut count = 0;
        let mut size = SIZE::default();
        GetTextExtentExPointW(
            dc,
            text.as_ptr(),
            text.len() as _,
            width.max(1),
            &mut count,
            null_mut(),
            &mut size,
        );
        count.max(0) as usize
    }
}

fn preferred_height(panel: HWND, w: i32) -> i32 {
    let g = layout::get();
    unsafe {
        let label = GetDlgItem(panel, 204);
        let mut text = [0u16; 512];
        let count = GetWindowTextW(label, text.as_mut_ptr(), text.len() as _).max(0) as usize;
        let dc = GetDC(label);
        if dc.is_null() {
            return g.v(117);
        }
        let saved = SaveDC(dc);
        let font = SendMessageW(label, WM_GETFONT, 0, 0);
        if font != 0 {
            SelectObject(dc, font as _);
        }
        let width = w - g.v(36) - 3;
        let n = if fit(dc, &text[..count], width) == count {
            1
        } else {
            lines(&text[..count], 3, |s| fit(dc, s, width))
                .len()
                .clamp(1, 3) as i32
        };
        let mut metrics = TEXTMETRICW::default();
        GetTextMetricsW(dc, &mut metrics);
        RestoreDC(dc, saved);
        ReleaseDC(label, dc);
        g.v(56) + n * (metrics.tmHeight + g.v(1)).max(g.v(19))
    }
}

// Anchor a growing draft to the bottom edge. Re-layout only when the number
// of wrapped lines changes, never for a level update.
pub fn resize(panel: HWND) {
    unsafe {
        if IsWindowVisible(panel) == 0 {
            return;
        }
        let mut size = RECT::default();
        GetClientRect(panel, &mut size);
        if preferred_height(panel, size.right) != size.bottom {
            show(panel, false, IsWindowVisible(GetDlgItem(panel, 205)) != 0);
        }
    }
}

fn dimensions(panel: HWND, captions: bool, work: RECT) -> (i32, i32) {
    let d = layout::get().dpi;
    let width = scale(if captions { 770 } else { 448 }, d);
    let w = width.min((work.right - work.left - 20).max(1));
    let height = if captions {
        scale(146, d)
    } else {
        preferred_height(panel, w)
    };
    let h = height.min((work.bottom - work.top - 20).max(1));
    unsafe {
        let radius = scale(if captions { 26 } else { 23 }, d) * 2;
        let clip = CreateRoundRectRgn(0, 0, w + 1, h + 1, radius, radius);
        if !clip.is_null() && SetWindowRgn(panel, clip, 1) == 0 {
            DeleteObject(clip);
        }
    }
    (w, h)
}

fn place(panel: HWND, id: i32, x: i32, y: i32, w: i32, h: i32, visible: bool) {
    let d = layout::get().dpi;
    unsafe {
        SetWindowPos(
            GetDlgItem(panel, id),
            null_mut(),
            scale(x, d),
            scale(y, d),
            scale(w, d).max(1),
            scale(h, d).max(1),
            SWP_NOZORDER
                | SWP_NOACTIVATE
                | SWP_NOCOPYBITS
                | if visible {
                    SWP_SHOWWINDOW
                } else {
                    SWP_HIDEWINDOW
                },
        );
    }
}

pub fn show(panel: HWND, captions: bool, secondary: bool) {
    unsafe {
        let shown = IsWindowVisible(panel) != 0;
        if shown && captions && (IsWindowVisible(GetDlgItem(panel, 502)) != 0) == secondary {
            return;
        }
        let work = work_area(if shown && captions {
            panel
        } else {
            GetForegroundWindow()
        });
        let (w, h) = dimensions(panel, captions, work);
        let points = w * 96 / layout::get().dpi.max(1);
        if captions {
            place(
                panel,
                501,
                62,
                12,
                points - 124,
                if secondary { 58 } else { 122 },
                true,
            );
            place(panel, 502, 62, 74, points - 124, 60, secondary);
            place(panel, CAP_SIGNAL, 16, 15, 32, 20, true);
            place(panel, CAP_PAUSE, 16, 45, 32, 32, true);
            place(panel, CAP_STOP, 16, 86, 32, 32, true);
            place(panel, CAP_CLOSE, points - 44, 12, 31, 31, true);
        } else {
            place(panel, 201, 16, 13, 36, 24, true);
            place(
                panel,
                202,
                61,
                11,
                points - if secondary { 228 } else { 130 },
                28,
                true,
            );
            place(panel, 203, points - 62, 10, 48, 29, !secondary);
            let body = h * 96 / layout::get().dpi.max(1) - 53;
            place(panel, 204, 18, 44, points - 36, body, true);
            place(panel, 205, points - 162, 10, 110, 30, secondary);
            place(panel, 206, points - 44, 10, 30, 30, secondary);
        }
        let x = (work.left + work.right - w) / 2;
        let y = work.bottom - h - scale(if captions { 40 } else { 24 }, layout::get().dpi);
        SetWindowPos(
            panel,
            HWND_TOPMOST,
            x,
            y,
            w,
            h,
            SWP_SHOWWINDOW | SWP_NOACTIVATE | if shown && captions { SWP_NOMOVE } else { 0 },
        );
        // A STATIC that shrinks from four centred lines to two can keep
        // pixels from its previous layout, including half a line of text.
        // Refresh children too, but only on a layout transition.
        RedrawWindow(
            panel,
            null_mut(),
            null_mut(),
            RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_NOERASE,
        );
    }
}

fn backdrop(b: &mut Brush, f: Frame, caption: bool, p: Colors) {
    let [x, y, w, h] = f;
    let dark = caption || p.dark;
    let base = if caption && !p.contrast {
        PLUM
    } else {
        p.field
    };
    b.pixels.fill(tone(base, 255));
    let radius = if caption { 26. } else { 23. };
    if p.glass {
        let (start, end, top) = if dark {
            (rgb(0x255967), rgb(0x923d70), rgb(0x6e55b7))
        } else {
            (rgb(0xc3f3f4), rgb(0xffdfed), rgb(0xe1deff))
        };
        let opacity = if caption {
            100
        } else if p.dark {
            47
        } else {
            171
        };
        b.panel(
            f,
            radius,
            &ramp(
                (x, y),
                (x + w, y),
                &[(start, opacity), (base, 0), (end, opacity)],
            ),
        );
        b.panel(
            f,
            radius,
            &ramp((x, y), (x, y + h), &[(top, opacity), (base, 0)]),
        );
        b.rim(f, radius, if dark { 110 } else { 255 });
    } else {
        b.stroke(
            &rounded(inset(f, 0.7), radius - 0.7),
            1.4,
            &ink(if caption && !p.contrast { WHITE } else { p.dim }, 255),
        );
    }
}

pub(super) fn tile(hwnd: HWND, id: i32, area: RECT) -> Option<Brush> {
    let mut size = RECT::default();
    let mut origin = POINT::default();
    unsafe {
        let parent = if id == 0 { hwnd } else { GetParent(hwnd) };
        GetClientRect(parent, &mut size);
        if parent != hwnd {
            MapWindowPoints(hwnd, parent, &mut origin, 1);
        }
        let d = layout::get().dpi.max(1) as f32 / 96.;
        let mut b = Brush::new(Pixmap::new(area.right as u32, area.bottom as u32)?, d);
        let frame = [
            -(origin.x as f32) / d,
            -(origin.y as f32) / d,
            size.right as f32 / d,
            size.bottom as f32 / d,
        ];
        let caption = if id == 0 {
            !GetDlgItem(parent, 501).is_null()
        } else {
            id >= 501
        };
        backdrop(&mut b, frame, caption, colors());
        Some(b)
    }
}

pub fn background(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut area = RECT::default();
        GetClientRect(hwnd, &mut area);
        if let Some(b) = tile(hwnd, 0, area) {
            b.blit(dc, area);
        }
        EndPaint(hwnd, &ps);
    }
}

pub fn meter(draw: &DRAWITEMSTRUCT) {
    let id = draw.CtlID as i32;
    let Some(mut b) = tile(draw.hwndItem, id, draw.rcItem) else {
        return;
    };
    if id == CAP_SIGNAL {
        let (samples, recording) = CAPTION.get();
        if let Some(samples) = samples {
            meters::live(&mut b, &samples, false, false);
        } else {
            let tint = if colors().contrast {
                colors().ink
            } else if recording {
                PINK
            } else {
                SEA
            };
            b.dot(b.w / 2., b.h / 2., 7., tint, 45);
            b.dot(b.w / 2., b.h / 2., 3.7, tint, 255);
        }
    } else if unsafe { IsWindowVisible(GetDlgItem(GetParent(draw.hwndItem), 205)) != 0 } {
        b.glyph(COPY_ORIGINAL, b.w / 2., b.h / 2., colors().mint);
    } else {
        meters::live(&mut b, &LEVELS.get(), false, true);
    }
    b.blit(draw.hDC, draw.rcItem);
}

pub fn color(dc: HDC, hwnd: HWND) -> isize {
    let p = colors();
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        SetTextColor(dc, p.ink);
        if p.contrast {
            return GetSysColorBrush(COLOR_WINDOW) as isize;
        }
        let id = GetDlgCtrlID(hwnd);
        if matches!(id,201..=206|501..=CAP_CLOSE) {
            return GetStockObject(HOLLOW_BRUSH) as isize;
        }
        SetDCBrushColor(dc, p.field);
        GetStockObject(DC_BRUSH) as isize
    }
}

// Wrap by measured glyph width, not a fixed character limit. If the panel
// overflows, keep consecutive final lines rather than hiding a middle phrase.
fn lines(text: &[u16], max: usize, fit: impl Fn(&[u16]) -> usize) -> Vec<Vec<u16>> {
    let mut rest = text;
    let mut out = Vec::new();
    let is_space = |v: &u16| matches!(*v, 9 | 10 | 13 | 32);
    while !rest.is_empty() {
        let n = fit(rest).clamp(1, rest.len());
        let mut end = if let Some(index) = rest[..n].iter().position(|&v| v == 10 || v == 13) {
            index
        } else if n == rest.len() || is_space(&rest[n]) {
            n
        } else {
            rest[..n]
                .iter()
                .rposition(is_space)
                .filter(|&i| i > 0)
                .unwrap_or(n)
        };
        if end > 0 && end < rest.len() && (0xdc00..=0xdfff).contains(&rest[end]) {
            if end == 1 {
                end += 1;
            } else {
                end -= 1;
            }
        }
        if end > 0 {
            while end < rest.len() && (0x300..=0x36f).contains(&rest[end]) {
                end += 1;
            }
            out.push(rest[..end].to_vec());
        }
        rest = &rest[end..];
        while rest.first().is_some_and(is_space) {
            rest = &rest[1..];
        }
    }
    if out.len() > max {
        out.drain(..out.len() - max);
        let leading = &mut out[0];
        leading.insert(0, 0x2026);
        // Prefer a complete first word. Fall back to character boundaries
        // for a single word wider than the panel.
        if fit(leading) < leading.len()
            && let Some(boundary) = leading.iter().position(is_space)
            && boundary + 1 < leading.len()
        {
            leading.drain(1..boundary);
        }
        if leading.len() > 1 && leading[1] != 32 {
            leading.insert(1, 32);
            if fit(leading) < leading.len() {
                leading.remove(1);
            }
        }
        while leading.len() > 1 && fit(leading) < leading.len() {
            let mut end = 2;
            while end < leading.len() && matches!(leading[end],0xdc00..=0xdfff|0x300..=0x36f) {
                end += 1;
            }
            leading.drain(1..end);
        }
    }
    out
}

fn layout_text(dc: HDC, area: RECT, title: &[u16], center: bool, limit: usize) {
    let mut metrics = TEXTMETRICW::default();
    unsafe {
        GetTextMetricsW(dc, &mut metrics);
        let stride = metrics.tmHeight.max(1) + layout::get().v(1);
        let limit = limit.min((area.bottom / stride).max(1) as usize);
        let rows = lines(title, limit, |chars| fit(dc, chars, area.right - 2));
        let mut row = area;
        if center {
            row.top = (area.bottom - stride * rows.len() as i32) / 2;
        }
        let flags = DT_NOPREFIX | DT_SINGLELINE | if center { DT_CENTER } else { DT_LEFT };
        for value in &rows {
            DrawTextW(dc, value.as_ptr(), value.len() as _, &mut row, flags);
            row.top += stride;
        }
    }
}

pub(super) fn label(hwnd: HWND, id: i32, dc: HDC, area: RECT, title: &[u16]) {
    if let Some(mut b) = tile(hwnd, id, area) {
        let p = colors();
        if id == 203 {
            b.panel(b.bounds(), 14., &ink(p.ink, 18));
        }
        b.blit(dc, area);
        let caption = id == 501 || id == 502;
        let color = if p.contrast {
            p.ink
        } else {
            match id {
                501 => WHITE,
                502 => SEA,
                203 => p.dim,
                _ => p.ink,
            }
        };
        unsafe {
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, color);
            if matches!(id, 202 | 203) {
                let mut row = area;
                let flags = DT_NOPREFIX
                    | DT_SINGLELINE
                    | DT_VCENTER
                    | DT_END_ELLIPSIS
                    | if id == 203 { DT_CENTER } else { 0 };
                DrawTextW(dc, title.as_ptr(), title.len() as i32, &mut row, flags);
            } else {
                let rows = if !caption {
                    3
                } else if id == 501 && IsWindowVisible(GetDlgItem(GetParent(hwnd), 502)) == 0 {
                    4
                } else {
                    2
                };
                layout_text(dc, area, title, caption, rows);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn long_caption_keeps_a_continuous_suffix() {
        for input in [
            "Раз два три четыре пять шесть семь",
            "Привет! One two three four five 🌳",
            "WWWWWWWWWWWWWWWWWWW🙂e\u{301}🌍",
        ] {
            let data: Vec<_> = input.encode_utf16().collect();
            for limit in 5..12 {
                let rows = lines(&data, 2, |s| s.len().min(limit));
                assert!(rows.len() <= 2);
                let (head, tail) = (rows.first().unwrap(), rows.last().unwrap());
                assert_eq!(head[0], 0x2026);
                let last = String::from_utf16(tail).unwrap();
                assert!(input.ends_with(&last));
                let previous = String::from_utf16(&head[1..])
                    .unwrap()
                    .trim_start()
                    .to_owned();
                assert!(
                    input
                        .strip_suffix(&last)
                        .unwrap()
                        .trim_end()
                        .ends_with(previous.trim_end())
                );
            }
        }
    }
    #[test]
    fn short_captions_need_no_ellipsis() {
        let value: Vec<_> = "Это строка".encode_utf16().collect();
        let rows = lines(&value, 2, |s| s.len());
        assert_eq!(rows, [value]);
    }
}

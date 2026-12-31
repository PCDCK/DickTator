//! A native multiline edit keeps keyboard, IME, accessibility and undo.
//! Only an empty prompt and the visibility of the standard scrollbar change.
use super::*;

pub fn install(hwnd: HWND, id: i32) {
    unsafe {
        SetWindowSubclass(hwnd, Some(edit), 2, id as usize);
    }
}

fn content_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe {
        SendMessageW(hwnd, EM_GETRECT, 0, (&raw mut rect) as isize);
    }
    rect
}

fn prompt(hwnd: HWND, dc: HDC, id: i32) {
    if dc.is_null() || !matches!(id, 115 | TYPED) {
        return;
    }
    unsafe {
        if GetWindowTextLengthW(hwnd) != 0 {
            return;
        }
        let saved = SaveDC(dc);
        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
        if font != 0 {
            SelectObject(dc, font as _);
        }
        SetBkMode(dc, TRANSPARENT as _);
        SetTextColor(dc, colors().dim);
        let mut rect = content_rect(hwnd);
        rect.left += layout::get().v(3);
        let text = if id == TYPED {
            ui_wide!("Введи текст…", "Enter text…")
        } else if IsDlgButtonChecked(GetParent(hwnd), 111) == BST_CHECKED {
            ui_wide!("Поставь курсор сюда", "Place the cursor here")
        } else {
            ui_wide!(
                "Скопируй текст с баннера и вставь сюда",
                "Copy the text from the panel and paste it here"
            )
        };
        DrawTextW(
            dc,
            text,
            -1,
            &mut rect,
            DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        RestoreDC(dc, saved);
    }
}

pub fn scroll(hwnd: HWND) {
    unsafe {
        let area = content_rect(hwnd);
        let height = area.bottom - area.top;
        if height < 2 || area.right <= area.left {
            return;
        }
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return;
        }
        let saved = SaveDC(dc);
        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
        if font != 0 {
            SelectObject(dc, font as _);
        }
        let mut metrics = TEXTMETRICW::default();
        GetTextMetricsW(dc, &mut metrics);
        RestoreDC(dc, saved);
        ReleaseDC(hwnd, dc);
        let lines = SendMessageW(hwnd, EM_GETLINECOUNT, 0, 0);
        let need = lines > (height / metrics.tmHeight.max(1)).max(1) as isize;
        let shown = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VSCROLL != 0;
        if need != shown {
            ShowScrollBar(hwnd, SB_VERT, need.into());
        }
    }
}

unsafe extern "system" fn edit(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        let answer = DefSubclassProc(hwnd, msg, w, l);
        if data as i32 != 115 && matches!(msg, WM_SIZE | WM_SETTEXT | WM_SETFONT) {
            scroll(hwnd);
        }
        match msg {
            WM_PAINT if matches!(data as i32, 115 | TYPED) && GetWindowTextLengthW(hwnd) == 0 => {
                let dc = GetDC(hwnd);
                if !dc.is_null() {
                    prompt(hwnd, dc, data as i32);
                    ReleaseDC(hwnd, dc);
                }
            }
            WM_PRINTCLIENT => prompt(hwnd, w as HDC, data as i32),
            _ => {}
        }
        answer
    }
}

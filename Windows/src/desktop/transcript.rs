//! Selectable, accessible transcript. Keep a plain version for comparison
//! and as a fallback on systems without the native Rich Edit control.
use super::{
    layout::{self, CUE, RESULT},
    paint::transcript_colors,
    project::timestamp,
    ui::ACTION,
};
use dicktator_core::studio::{Cue, Meter, Mode, Track};
use std::{fmt::Write, ptr, sync::OnceLock};
use windows::Win32::UI::Controls::RichEdit::*;
use windows_sys::Win32::UI::{
    Controls::EM_GETSEL,
    Shell::{DefSubclassProc, SetWindowSubclass},
};
use windows_sys::{
    Win32::{Foundation::HWND, System::LibraryLoader::*, UI::WindowsAndMessaging::*},
    core::w,
};

#[derive(Copy, Clone)]
enum Part {
    Time,
    Speaker,
    Original,
    Draft,
    Translation,
    Text,
    Break,
}

#[derive(Default)]
pub struct Transcript {
    pub plain: String,
    parts: Vec<(Part, usize)>,
    markers: Vec<(u32, u64)>,
    units: u32,
}

impl Transcript {
    pub fn from_cues(mode: Mode, tracks: &[Track], cues: &[Cue], meters: &[Meter]) -> Self {
        let mut out = Self::default();
        for cue in cues {
            if mode == Mode::Text {
                out.push(Part::Text, &cue.translated);
            } else {
                out.line(
                    tracks,
                    cue.track,
                    Some(cue.start),
                    &cue.original,
                    &cue.translated,
                );
            }
        }
        for (i, meter) in meters.iter().enumerate() {
            if !meter.draft.is_empty() {
                out.line(tracks, i, None, &meter.draft, &meter.translated);
            }
        }
        out
    }

    pub fn clear(&mut self) {
        self.plain.clear();
        self.parts.clear();
        self.markers.clear();
        self.units = 0;
    }
    pub fn timestamp_at(&self, offset: u32) -> Option<u64> {
        let end = self.markers.partition_point(|&(pos, _)| pos <= offset);
        let &(pos, time) = self.markers.get(end.checked_sub(1)?)?;
        (offset - pos <= 8).then_some(time)
    }
    pub fn phrase_at(&self, offset: u32) -> usize {
        self.markers
            .partition_point(|&(pos, _)| pos <= offset)
            .saturating_sub(1)
    }

    fn push(&mut self, part: Part, text: &str) {
        self.plain.push_str(text);
        self.parts.push((part, self.plain.len()));
        // Rich Edit counts a paragraph separator as one UTF-16 unit.
        self.units += if matches!(part, Part::Break) {
            1
        } else {
            text.encode_utf16().count() as u32
        };
    }

    fn line(
        &mut self,
        tracks: &[Track],
        track: usize,
        start: Option<u64>,
        speech: &str,
        translation: &str,
    ) {
        if !self.plain.is_empty() {
            self.push(Part::Break, "\n\n");
        }
        if let Some(ms) = start {
            self.markers.push((self.units, ms));
        }
        let time = start.map(timestamp).unwrap_or_else(|| "•••".into());
        self.push(Part::Time, &format!("{time}\t"));
        if tracks.len() > 1 {
            self.push(Part::Speaker, &format!("{}\n", tracks[track].name));
        }
        self.push(
            if start.is_some() {
                Part::Original
            } else {
                Part::Draft
            },
            speech,
        );
        if !translation.is_empty() {
            self.push(Part::Translation, &format!("\n{translation}"));
        }
    }

    fn rtf(&self, colors: [u32; 5], interactive: bool) -> String {
        let mut out = String::from(r"{\rtf1\ansi\deff0\uc1{\fonttbl{\f0 Segoe UI;}}{\colortbl ;");
        for value in &colors[1..] {
            let [r, g, b, _] = value.to_le_bytes();
            let _ = write!(out, r"\red{r}\green{g}\blue{b};");
        }
        out.push_str(r"}\viewkind4\pard ");
        let mut index = 0;
        for &(part, end) in &self.parts {
            let text = &self.plain[index..end];
            index = end;
            out.push_str(match part {
                Part::Time if interactive => r"\pard\li1185\fi-1185\tx1185\sa145\f0\fs19\b0\cf3 ",
                Part::Time => r"\pard\li1185\fi-1185\tx1185\sa145\f0\fs19\b0\cf2 ",
                Part::Speaker => r"\f0\fs18\b\cf3 ",
                Part::Original => r"\f0\fs22\b0\cf1 ",
                Part::Draft => r"\f0\fs22\b0\cf2 ",
                Part::Translation => r"\f0\fs22\b0\cf4 ",
                Part::Text => r"\f0\fs24\b0\cf1 ",
                Part::Break => {
                    out.push_str(r"\par ");
                    continue;
                }
            });
            if matches!(part, Part::Text) {
                for (i, line) in text.split('\n').enumerate() {
                    if i != 0 {
                        out.push_str(r"\par ");
                    }
                    escape(&mut out, line);
                }
            } else {
                escape(&mut out, text);
            }
        }
        out.push('}');
        out
    }

    pub fn stream(&self, control: HWND, interactive: bool) -> bool {
        let input = self.rtf(transcript_colors(), interactive);
        let mut cursor = input.as_bytes();
        let mut stream = EDITSTREAM {
            dwCookie: (&raw mut cursor) as usize,
            dwError: 0,
            pfnCallback: Some(read),
        };
        // EM_STREAMIN consumes the stream synchronously on this UI thread.
        let read = unsafe {
            SendMessageW(
                control,
                EM_STREAMIN,
                SF_RTF as usize,
                (&raw mut stream) as isize,
            )
        };
        stream.dwError == 0 && read > 0
    }
}

// No RTF instructions, objects or color escapes can come from a track name,
// a translation or a recognized sentence. Unicode uses signed UTF-16 units.
fn escape(output: &mut String, input: &str) {
    for unit in input.encode_utf16() {
        match unit {
            9 => output.push_str(r"\tab "),
            10 => output.push_str(r"\line "),
            13 => (),
            92 | 123 | 125 => {
                output.push('\\');
                output.push(unit as u8 as char);
            }
            32..=126 => output.push(unit as u8 as char),
            _ => {
                let _ = write!(output, r"\u{}?", unit as i16);
            }
        }
    }
}

unsafe extern "system" fn read(cookie: usize, dst: *mut u8, length: i32, copied: *mut i32) -> u32 {
    if cookie == 0 || dst.is_null() || length < 0 || copied.is_null() {
        return 1;
    }
    unsafe {
        let cursor = &mut *(cookie as *mut &[u8]);
        let n = cursor.len().min(length as usize);
        ptr::copy_nonoverlapping(cursor.as_ptr(), dst, n);
        *cursor = &cursor[n..];
        *copied = n as i32;
    }
    0
}

unsafe extern "system" fn click_time(
    edit: HWND,
    msg: u32,
    w: usize,
    l: isize,
    _: usize,
    _: usize,
) -> isize {
    unsafe {
        let ret = DefSubclassProc(edit, msg, w, l);
        if msg == WM_LBUTTONUP
            && layout::get().screen.review
            && (0..layout::get().v(62)).contains(&(l as i16 as i32))
        {
            let (mut from, mut to) = (0u32, 0u32);
            SendMessageW(
                edit,
                EM_GETSEL,
                (&raw mut from) as usize,
                (&raw mut to) as isize,
            );
            if from == to {
                PostMessageW(
                    GetParent(edit),
                    ACTION,
                    CUE as usize | ((from as usize) << 16),
                    0,
                );
            }
        }
        ret
    }
}

pub fn install(parent: HWND) -> bool {
    static LOADED: OnceLock<bool> = OnceLock::new();
    // Keep the library loaded for the lifetime of its registered window class.
    if !*LOADED.get_or_init(|| unsafe {
        !LoadLibraryExW(
            w!("msftedit.dll"),
            ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
        .is_null()
    }) {
        return false;
    }
    unsafe {
        let previous = GetDlgItem(parent, RESULT);
        let style = GetWindowLongW(previous, GWL_STYLE) as u32;
        let edit = CreateWindowExW(
            0,
            MSFTEDIT_CLASS.0,
            w!(""),
            style,
            0,
            0,
            1,
            1,
            parent,
            RESULT as _,
            GetModuleHandleW(ptr::null()),
            ptr::null(),
        );
        if edit.is_null() {
            return false;
        }
        SetWindowPos(
            edit,
            previous,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        );
        DestroyWindow(previous);
        SetWindowSubclass(edit, Some(click_time), 1, 0);
        SendMessageW(edit, EM_AUTOURLDETECT, 0, 0);
        SendMessageW(edit, EM_SETUNDOLIMIT, 0, 0);
        SendMessageW(edit, EM_EXLIMITTEXT, 0, i32::MAX as isize);
        true
    }
}

pub fn style(parent: HWND) {
    unsafe {
        let color = transcript_colors()[0];
        SendDlgItemMessageW(parent, RESULT, EM_SETBKGNDCOLOR, 0, color as isize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_indices_match_rich_edit_utf16_and_paragraphs() {
        let mut t = Transcript::default();
        t.line(&[], 0, Some(555), "🙂 да", "yes");
        t.line(&[], 0, Some(8900), "ok", "ок");
        assert_eq!(t.timestamp_at(0), Some(555));
        assert_eq!(t.timestamp_at(9), None);
        let offset = "00:00:00\t🙂 да\nyes\n".encode_utf16().count() as u32;
        assert_eq!(t.timestamp_at(offset), Some(8900));
        assert_eq!(t.timestamp_at(offset + 7), Some(8900));
        t.clear();
        assert_eq!(t.timestamp_at(offset), None);
    }

    #[test]
    fn escapes_entire_input_including_backslashes_and_surrogates() {
        let mut result = String::new();
        escape(&mut result, "{\\rtf1}\tЯ\n🦀");
        assert_eq!(result, r"\{\\rtf1\}\tab \u1071?\line \u-10178?\u-8832?");
    }
}

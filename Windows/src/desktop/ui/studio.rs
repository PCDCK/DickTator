//! Create the Studio controls only when a user opens Studio or a file.
//! A native edit keeps its original notification target. Create each child
//! directly on the final dialog, never under a temporary parent.
use super::*;
use windows_sys::Win32::System::SystemServices::{
    SS_CENTER, SS_CENTERIMAGE, SS_ENDELLIPSIS, SS_NOPREFIX, SS_OWNERDRAW,
};

enum Kind {
    Button,
    Check,
    Edit,
    Label,
    Language,
    Menu,
    Meter,
    Seek,
}
use Kind::*;

// Declaration order is also the keyboard traversal order. The native text
// remains available to Narrator when an action uses a symbol on screen.
const ITEMS: &[(i32, Kind, &str)] = &[
    (SUBTITLE, Label, ""),
    (FOLDER, Button, "Папка записи"),
    (ACTIVITY, Label, "Готов к записи"),
    (CLOCK, Label, "00:00:00"),
    (WAVE, Meter, ""),
    (START, Button, "Записать"),
    (PAUSE, Button, "Пауза"),
    (SOURCES, Label, "Источники"),
    (REFRESH, Button, "Обновить"),
    (ADD, Button, "+ Приложение"),
    (INPUT, Menu, ""),
    (METER, Meter, ""),
    (FIRST_LANG, Language, "RU"),
    (FIRST_LANG + 1, Language, "EN"),
    (REMOVE, Button, "Выкл."),
    (GAIN, Button, ""),
    (MUTE, Check, ""),
    (FIRST_APP, Menu, ""),
    (METER + 1, Meter, ""),
    (FIRST_LANG + 2, Language, "RU"),
    (FIRST_LANG + 3, Language, "EN"),
    (REMOVE + 1, Button, "Убрать приложение"),
    (GAIN + 1, Button, ""),
    (MUTE + 1, Check, ""),
    (SECOND_APP, Menu, ""),
    (LAST_METER, Meter, ""),
    (FIRST_LANG + 4, Language, "RU"),
    (LAST_LANG, Language, "EN"),
    (LAST_REMOVE, Button, "Убрать приложение"),
    (LAST_GAIN, Button, ""),
    (LAST_MUTE, Check, ""),
    (TRANSLATE, Check, "Перевод"),
    (FLOAT, Check, "Поверх окон"),
    (CHOOSE, Button, "Выбрать файл"),
    (AUDIO_LABEL, Label, "Звук файла"),
    (AUDIO_STREAM, Menu, ""),
    (LANGUAGE, Label, "Язык речи"),
    (SOURCE_RU, Language, "RU"),
    (SOURCE_EN, Language, "EN"),
    (SWAP, Button, "С русского на английский"),
    (AUTO_LANGUAGE, Check, "Авто"),
    (CLEAR_TYPED, Button, "Очистить"),
    (TYPED, Edit, ""),
    (PROCESS, Button, "Распознать"),
    (PROGRESS, Label, ""),
    (MESSAGE, Label, ""),
    (WAV_FOLDER, Button, "Открыть папку WAV"),
    (HEADER, Label, "Расшифровка"),
    (COPY_ORIGINAL, Button, "Коп. текст"),
    (COPY_TRANSLATED, Button, "Коп. перевод"),
    (EXPORT, Button, "Сохранить"),
    (EXPAND, Button, ""),
    (CLEAR_RESULT, Button, "Очистить результат"),
    (FIND, Label, "Поиск"),
    (LOCATE, Button, "К фразе"),
    (PAGE_RANGE, Menu, ""),
    (QUERY, Edit, ""),
    (MATCHES, Label, ""),
    (RESET_QUERY, Button, "Сбросить"),
    (EDIT, Button, "Правка"),
    (EDIT_COUNT, Label, ""),
    (PREVIOUS, Button, "Назад"),
    (PHRASE, Label, ""),
    (NEXT, Button, "Далее"),
    (PLAY, Button, ""),
    (BACK_FIVE, Button, ""),
    (FORWARD_FIVE, Button, ""),
    (POSITION, Label, ""),
    (SOLO, Menu, ""),
    (SAVE_WAV, Button, ""),
    (FIRST_WAVE, Button, ""),
    (FIRST_WAVE + 1, Button, ""),
    (FIRST_WAVE + 2, Button, ""),
    (LAST_WAVE, Button, ""),
    (SEEK, Seek, "Позиция воспроизведения"),
    (REPLAY, Button, ""),
    (SPEAKER, Label, ""),
    (RESET_PHRASE, Button, "Вернуть исходный текст"),
    (ORIGINAL_LABEL, Label, ""),
    (ORIGINAL, Edit, ""),
    (TRANS_LABEL, Label, ""),
    (SUGGEST, Button, ""),
    (TRANS, Edit, ""),
    (EDIT_INFO, Label, ""),
    (DISCARD, Button, "Отмена"),
    (SAVE_COPY, Button, "Сохранить копию"),
    (RESULT, Edit, ""),
    (EMPTY, Label, "Здесь появятся речь и перевод"),
];

impl Kind {
    fn control(&self, id: i32) -> (windows_sys::core::PCWSTR, u32) {
        let group = WS_TABSTOP | WS_GROUP;
        match self {
            Button => (WC_BUTTONW, WS_TABSTOP),
            Check => (WC_BUTTONW, WS_TABSTOP | BS_AUTOCHECKBOX as u32),
            Language => {
                let first = id == SOURCE_RU || id < LAST_LANG && (id - FIRST_LANG) % 2 == 0;
                (
                    WC_BUTTONW,
                    (BS_AUTORADIOBUTTON | BS_PUSHLIKE) as u32 | if first { group } else { 0 },
                )
            }
            Edit => {
                let multiline = group | WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL) as u32;
                let style = match id {
                    QUERY => group | ES_AUTOHSCROLL as u32,
                    RESULT => multiline | ES_READONLY as u32,
                    _ => multiline | ES_WANTRETURN as u32,
                };
                (WC_EDITW, style)
            }
            Label => (
                WC_STATICW,
                SS_NOPREFIX
                    | SS_CENTERIMAGE
                    | if id == EMPTY {
                        SS_CENTER
                    } else {
                        SS_ENDELLIPSIS
                    },
            ),
            Menu => (WC_COMBOBOXW, group | WS_VSCROLL | CBS_DROPDOWNLIST as u32),
            Meter => (WC_STATICW, SS_OWNERDRAW),
            Seek => (TRACKBAR_CLASSW, group | TBS_NOTICKS),
        }
    }
}

// Each group has one permanent representative. Once created, its controls
// survive navigation, lock and tray transitions without losing native state.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Common,
    Capture,
    Import,
    Review,
}

impl Group {
    fn of(id: i32) -> Self {
        match id {
            FOLDER..=LAST_REMOVE | FLOAT | GAIN..=LAST_MUTE => Self::Capture,
            CHOOSE..=PROGRESS | AUDIO_LABEL | AUDIO_STREAM | AUTO_LANGUAGE => Self::Import,
            PLAY..=SOLO | QUERY..=RESET_QUERY | FIND | SAVE_WAV | EDIT..=LAST_WAVE | LOCATE => {
                Self::Review
            }
            _ => Self::Common,
        }
    }

    pub(super) fn loaded(self, window: HWND) -> bool {
        let id = match self {
            Self::Common => RESULT,
            Self::Capture => INPUT,
            Self::Import => TYPED,
            Self::Review => SEEK,
        };
        unsafe { !GetDlgItem(window, id).is_null() }
    }
}

pub(super) fn install(window: HWND, group: Group) -> Option<Vec<HWND>> {
    unsafe {
        let instance = GetModuleHandleW(null_mut());
        let mut children = Vec::new();
        for (id, kind, text) in ITEMS {
            if Group::of(*id) != group {
                continue;
            }
            let (class, style) = kind.control(*id);
            // Leave WS_VISIBLE off until the layout for this page is ready.
            let control = CreateWindowExW(
                0,
                class,
                wide(text).as_ptr(),
                WS_CHILD | style,
                0,
                0,
                1,
                1,
                window,
                *id as _,
                instance,
                null_mut(),
            );
            if control.is_null() {
                for child in children {
                    DestroyWindow(child);
                }
                return None;
            }
            children.push(control);
        }
        Some(children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn studio_controls_have_independent_ids_and_native_language_groups() {
        let mut ids = std::collections::HashSet::new();
        for (id, kind, text) in ITEMS {
            assert!(*id >= SUBTITLE && ids.insert(*id));
            let (_, flags) = kind.control(*id);
            assert_eq!(flags & WS_VISIBLE, 0);
            if matches!(kind, Language) {
                assert_eq!(flags & WS_GROUP != 0, *text == "RU");
                assert_eq!(flags & WS_TABSTOP != 0, *text == "RU");
            }
        }
    }
}

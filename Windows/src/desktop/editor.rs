//! Inline corrections keep the player visible and edits local until Save Copy.
//! The full transcript index is stable while a search narrows the visible list.
use super::{
    files,
    layout::*,
    project::{Project, timestamp},
    ui::Ui,
};
use crate::interface::tr;
use dicktator_core::studio::{Correction, Cue, Mode, SuggestionJob};
use std::{collections::BTreeMap, sync::mpsc, thread};
use windows_sys::{Win32::UI::WindowsAndMessaging::*, core::w};

pub struct Editor {
    cues: Vec<Cue>,
    index: usize,
    changes: BTreeMap<usize, Correction>,
    translation: Option<SuggestionJob>,
    progress: String,
}

impl Editor {
    pub fn cancel_suggestions(&mut self) {
        self.translation = None;
        self.progress.clear();
    }

    pub fn pending(&self) -> bool {
        !self.changes.is_empty()
    }

    fn update(&mut self, original: String, translated: String) {
        self.set(self.index, original, translated);
    }

    fn set(&mut self, index: usize, original: String, translated: String) {
        let cue = &self.cues[index];
        if original == cue.original && translated == cue.translated {
            self.changes.remove(&index);
        } else {
            self.changes.insert(
                index,
                Correction {
                    index,
                    original,
                    translated,
                },
            );
        }
    }

    pub fn read(&mut self, ui: &Ui) {
        let read = |id| ui.read(id).replace("\r\n", "\n");
        self.update(read(ORIGINAL), read(TRANS));
        self.changed(ui);
    }

    fn changed(&self, ui: &Ui) {
        let count = self.changes.len();
        ui.title(
            EDIT_COUNT,
            &ui_format!("Изменено · {count}", "Edited · {count}"),
        );
        ui.enable(RESET_PHRASE, self.changes.contains_key(&self.index));
        ui.enable(SAVE_COPY, self.pending());
    }

    pub fn render(&self, ui: &Ui, job: &Project) {
        let i = self.index;
        let locked = job.busy() || self.translation.is_some();
        let cue = &self.cues[i];
        let track = &job.tracks[cue.track];
        let ru = cue.source_language(track) == "ru";
        ui.title(HEADER, tr("Правка фраз", "Edit cues"));
        ui.title(PHRASE, &format!("{} / {}", i + 1, self.cues.len()));
        ui.title(REPLAY, &timestamp(cue.start));
        ui.title(SPEAKER, &track.name);
        ui.title(
            ORIGINAL_LABEL,
            if ru {
                tr("Оригинал · RU", "Original · RU")
            } else {
                tr("Оригинал · EN", "Original · EN")
            },
        );
        ui.title(
            TRANS_LABEL,
            if ru {
                tr("Перевод · EN", "Translation · EN")
            } else {
                tr("Перевод · RU", "Translation · RU")
            },
        );
        let (original, translated) = self
            .changes
            .get(&i)
            .map_or((&cue.original, &cue.translated), |c| {
                (&c.original, &c.translated)
            });
        for (id, value) in [(ORIGINAL, original), (TRANS, translated)] {
            if ui.read(id).replace("\r\n", "\n") != *value {
                ui.title(id, &value.replace('\n', "\r\n"));
            }
            ui.enable(id, !locked);
        }
        ui.title(
            EDIT_INFO,
            if job.has_recording() {
                tr("Копия появится рядом с записью. Исходный проект и WAV сохранятся.", "The copy will be saved next to the recording. The original project and audio will be preserved.")
            } else {
                tr("Выбери папку для копии с текстом и субтитрами. Звук в копию не входит.", "Choose a folder for a copy with text and subtitles. Audio is excluded.")
            },
        );
        ui.enable(PREVIOUS, !locked && i > 0);
        ui.enable(NEXT, !locked && i + 1 < self.cues.len());
        ui.enable(REPLAY, job.reviewable() && !job.busy());
        ui.enable(DISCARD, !locked);
        ui.enable(SUGGEST, !job.busy());
        ui.title(
            SUGGEST,
            if self.translation.is_some() {
                &self.progress
            } else {
                tr("Перевести пустые поля", "Fill missing translations")
            },
        );
        ui.title(
            SAVE_COPY,
            if job.busy() {
                tr("Сохраняю…", "Saving…")
            } else {
                tr("Сохранить копию", "Save a copy")
            },
        );
        if locked {
            ui.enable(SAVE_COPY, false);
            ui.enable(RESET_PHRASE, false);
        } else {
            self.changed(ui);
        }
    }
}

impl Project {
    pub fn translating_gaps(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|e| e.translation.is_some())
    }

    pub fn poll_translation(&mut self) -> bool {
        let Some(editor) = self.editor.as_mut() else {
            return false;
        };
        let Some(worker) = editor.translation.as_mut() else {
            return false;
        };
        let state = worker.poll();
        if !state.done {
            let title = ui_format!(
                "Стоп · {} / {}",
                "Stop · {} / {}",
                state.completed,
                state.total
            );
            if editor.progress == title {
                return false;
            }
            editor.progress = title;
            return true;
        }
        editor.translation = None;
        if !state.error.is_empty() {
            self.notice = state.error.into();
            return true;
        }
        self.notice.confirm(ui_format!(
            "Заполнено переводов · {} из {}",
            "Translations filled · {} of {}",
            state.suggestions.len(),
            state.total
        ));
        for suggestion in state.suggestions {
            let i = suggestion.index;
            let original = editor
                .changes
                .get(&i)
                .map_or(&editor.cues[i].original, |c| &c.original)
                .clone();
            editor.set(i, original, suggestion.translated);
        }
        true
    }

    fn has_recording(&self) -> bool {
        self.mode == Mode::Record || self.state.restored.as_ref().is_some_and(|r| r.audio)
    }

    pub fn enter_editor(&mut self, selection: usize) -> bool {
        if self.busy() || !self.state.done || self.mode == Mode::Text || self.editor.is_some() {
            return false;
        }
        let Some(studio) = self.session.as_ref().and_then(|s| s.studio.as_ref()) else {
            return false;
        };
        let cues = studio.cues();
        if cues.is_empty() {
            return false;
        }
        let Some(index) = self.search.original(selection, cues.len()) else {
            return false;
        };
        self.search.expanded = true;
        self.editor = Some(Editor {
            cues,
            index,
            changes: BTreeMap::new(),
            translation: None,
            progress: String::new(),
        });
        self.go_to(index);
        true
    }

    fn go_to(&mut self, index: usize) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let Some(cue) = editor.cues.get(index) else {
            return;
        };
        let start = cue.start;
        editor.index = index;
        self.notice.clear();
        self.pause_playback();
        if self.reviewable() {
            self.seek(start, false);
        }
    }

    pub fn editor_action(&mut self, ui: &Ui, id: i32, capturing: bool) -> bool {
        if self.busy() || (self.translating_gaps() && !matches!(id, SUGGEST | REPLAY)) {
            return false;
        }
        let Some(editor) = &mut self.editor else {
            return false;
        };
        if matches!(id, PREVIOUS | NEXT | REPLAY | DISCARD) && editor.translation.is_none() {
            editor.read(ui);
        }
        match id {
            PREVIOUS if editor.index > 0 => {
                let index = editor.index - 1;
                self.go_to(index);
            }
            NEXT if editor.index + 1 < editor.cues.len() => {
                let index = editor.index + 1;
                self.go_to(index);
            }
            RESET_PHRASE => {
                editor.changes.remove(&editor.index);
                self.notice.clear();
            }
            REPLAY if capturing => {
                self.playback_error = tr(
                    "Чтобы прослушать запись, сначала останови захват звука.",
                    "Stop recording before playback.",
                )
                .into();
            }
            REPLAY => {
                let time = editor.cues[editor.index].start;
                if self.reviewable() {
                    self.seek(time, true);
                }
            }
            DISCARD => {
                if editor.pending()
                    && unsafe {
                        MessageBoxW(
                            ui.main,
                            ui_wide!("Отменить все правки?", "Discard all edits?"),
                            w!("DickTator"),
                            MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
                        ) != IDYES
                    }
                {
                    return false;
                }
                self.editor = None;
                self.pause_playback();
                self.notice.clear();
            }
            SAVE_COPY | SUGGEST => {
                if id == SUGGEST && editor.translation.take().is_some() {
                    self.notice.clear();
                    return true;
                }
                editor.read(ui);
                if id == SAVE_COPY && !editor.pending() {
                    return false;
                }
                if let Some(bad) = editor
                    .changes
                    .values()
                    .find(|c| c.original.trim().is_empty())
                {
                    let index = bad.index;
                    self.go_to(index);
                    self.notice = tr("Введи текст оригинала.", "Enter the original text.").into();
                    return true;
                }
                let patches = editor.changes.values().cloned().collect::<Vec<_>>();
                if id == SUGGEST {
                    let Some(studio) = self.session.as_ref().and_then(|s| s.studio.as_ref()) else {
                        return false;
                    };
                    self.notice.clear();
                    self.playback_error.clear();
                    match crate::recognition::assets()
                        .and_then(|assets| studio.suggest(assets.translations, &patches))
                    {
                        Ok(job) => {
                            editor.progress = tr("Остановить", "Stop").into();
                            editor.translation = Some(job);
                        }
                        Err(error) => self.notice = error.into(),
                    }
                    return true;
                }
                self.pause_playback();
                let dest = if self.has_recording() {
                    None
                } else {
                    let Ok(path) = files::choose(ui.main, true) else {
                        return true;
                    };
                    Some(path)
                };
                if let Some(studio) = self.session.as_ref().and_then(|s| s.studio.clone()) {
                    let (tx, rx) = mpsc::channel();
                    self.save = Some(rx);
                    self.notice.clear();
                    thread::spawn(move || {
                        let _ = tx.send(studio.revise(&patches, dest.as_deref()));
                    });
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_keeps_only_unsaved_drafts_and_handles_writers_that_finish_while_asleep() {
        let mut job = Project::new(Mode::File);
        job.editor = Some(Editor {
            cues: vec![Cue::default()],
            changes: BTreeMap::new(),
            index: 0,
            translation: None,
            progress: String::new(),
        });
        job.editor
            .as_mut()
            .unwrap()
            .update("Оригинал".into(), "Draft".into());
        job.search.query = "Draft".into();
        job.position = 1450;
        job.suspend();
        job.suspend();
        assert!(job.save.is_none());
        assert_eq!(job.position, 1450);
        assert_eq!(job.search.query, "Draft");

        let (tx, rx) = mpsc::channel();
        job.save = Some(rx);
        job.suspend();
        tx.send(Err("Failed to save")).unwrap();
        job.tick();
        assert_eq!(job.editor.as_ref().unwrap().changes[&0].translated, "Draft");

        let (tx, rx) = mpsc::channel();
        job.save = Some(rx);
        job.suspend();
        tx.send(Ok("saved".into())).unwrap();
        job.tick();
        assert!(job.editor.is_none());
        job.suspend();
        assert_eq!(job.position, 0);
        assert!(job.search.query.is_empty());
    }

    #[test]
    fn corrections_follow_the_selected_phrase_and_can_be_undone() {
        let mut editor = Editor {
            cues: vec![
                Cue {
                    original: "До".into(),
                    ..Cue::default()
                },
                Cue::default(),
            ],
            index: 0,
            changes: BTreeMap::new(),
            translation: None,
            progress: String::new(),
        };
        editor.update("После".into(), "After".into());
        editor.index = 1;
        editor.update("Потом".into(), "Later".into());
        editor.index = 0;
        assert_eq!(editor.changes[&0].original, "После");
        editor.update("До".into(), "".into());
        assert_eq!(editor.changes.len(), 1);
        assert_eq!(editor.changes[&1].translated, "Later");
    }
}

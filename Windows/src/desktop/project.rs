use super::{
    audio::Source, editor::Editor, layout::*, paint::Signal, playback::Player, session::Session,
    settings, transcript::Transcript,
};
use crate::recognition::{LANGUAGES, suffix};
use dicktator_core::studio::{
    AudioExport, Config, MediaTrack, Mode, Snapshot, Studio, Track, Waveform, audio_tracks,
    is_project, is_subtitle,
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

type Saved = Result<PathBuf, &'static str>;
type Probed = Result<Vec<MediaTrack>, &'static str>;

#[derive(Default)]
pub struct Notice {
    pub text: String,
    pub success: bool,
    pub folder: Option<PathBuf>,
}

impl From<&str> for Notice {
    fn from(text: &str) -> Self {
        Self {
            text: text.into(),
            success: false,
            folder: None,
        }
    }
}

impl Notice {
    pub fn clear(&mut self) {
        self.text.clear();
        self.success = false;
        self.folder = None;
    }
    pub fn confirm(&mut self, text: String) {
        self.text = text;
        self.success = true;
        self.folder = None;
    }
}

#[derive(Default)]
pub struct Media {
    pub tracks: Vec<MediaTrack>,
    pub selected: Option<usize>,
    pending: Option<Receiver<Probed>>,
}

impl Media {
    pub fn probing(&self) -> bool {
        self.pending.is_some()
    }
    fn chosen(&self) -> Option<&MediaTrack> {
        self.tracks.get(self.selected?)
    }
}

// Bound the work done by native Rich Edit on its UI thread. Search, copy,
// playback and export keep the full result and its original cue numbers.
const PAGE_SIZE: usize = 200;

#[derive(Default)]
pub struct Search {
    pub expanded: bool,
    pub query: String,
    pub matches: Option<Vec<usize>>,
    pub page: usize,
    pub pending: Option<Instant>,
}

impl Search {
    pub fn count(&self, total: usize) -> usize {
        self.matches.as_ref().map_or(total, Vec::len)
    }
    pub fn pages(&self, total: usize) -> usize {
        self.count(total).div_ceil(PAGE_SIZE)
    }
    pub fn ranges(&self, total: usize) -> Vec<String> {
        let n = self.count(total);
        (0..n)
            .step_by(PAGE_SIZE)
            .map(|i| format!("{}–{} из {n}", i + 1, (i + PAGE_SIZE).min(n)))
            .collect()
    }
    pub fn original(&self, row: usize, total: usize) -> Option<usize> {
        let offset = self.page * PAGE_SIZE + row;
        if let Some(hits) = &self.matches {
            hits.get(offset).copied()
        } else {
            (offset < total).then_some(offset)
        }
    }
    fn transcript(
        &self,
        studio: &Studio,
        mode: Mode,
        tracks: &[Track],
        total: usize,
    ) -> Transcript {
        let cues = if mode == Mode::Text {
            studio.cues()
        } else {
            studio.cues_at((0..PAGE_SIZE).filter_map(|i| self.original(i, total)))
        };
        Transcript::from_cues(mode, tracks, &cues, &[])
    }
}

pub struct Project {
    pub mode: Mode,
    pub source: [Option<Source>; 3],
    pub languages: [usize; 3],
    pub automatic_language: bool,
    pub gain: [u16; 3],
    pub muted: [bool; 3],
    pub player: Option<Player>,
    pub position: u64,
    pub solo: Option<usize>,
    pub waveform: Option<Arc<Waveform>>,
    pub resume_after_drag: bool,
    pub playback_error: String,
    pub three: bool,
    pub translate: bool,
    pub floating: bool,
    pub file: Option<PathBuf>,
    pub media: Media,
    pub folder: Option<PathBuf>,
    pub state: Snapshot,
    pub running: bool,
    pub stopping: bool,
    pub session: Option<Session>,
    pub tracks: Vec<Track>,
    pub notice: Notice,
    pub signal: Signal,
    pub result: Transcript,
    pub search: Search,
    pub editor: Option<Editor>,
    pub copied: Option<bool>,
    pub save: Option<Receiver<Saved>>,
    pub wav: Option<Arc<AudioExport>>,
    discard: bool,
}

pub fn timestamp(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        ms / 3_600_000,
        ms / 60000 % 60,
        ms / 1000 % 60
    )
}

impl Project {
    pub fn new(mode: Mode) -> Self {
        let mut languages = [0, 1, 1];
        let mut folder = None;
        if mode.streams() {
            languages[0] = usize::from(settings::read("StudioMic").as_deref() == Some("en"));
            languages[1] = usize::from(settings::read("StudioApp").as_deref() != Some("ru"));
            if mode == Mode::Record {
                folder = settings::read("StudioDirectory")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute());
            }
        } else {
            let key = if mode == Mode::Text {
                "StudioText"
            } else {
                "StudioFile"
            };
            languages[0] = usize::from(settings::read(key).as_deref() == Some("en"));
        }
        let translate = mode == Mode::Text
            || settings::read(&format!("StudioTranslate{mode:?}")).as_deref() != Some("off");
        Self {
            mode,
            source: [Some(Source::Mic(String::new())), None, None],
            languages,
            automatic_language: true,
            gain: [100; 3],
            muted: [false; 3],
            player: None,
            position: 0,
            solo: None,
            waveform: None,
            resume_after_drag: false,
            playback_error: String::new(),
            three: false,
            translate,
            floating: mode == Mode::Live,
            file: None,
            media: Media::default(),
            folder,
            state: Snapshot::default(),
            running: false,
            stopping: false,
            session: None,
            tracks: vec![],
            notice: Notice::default(),
            signal: Signal::default(),
            result: Transcript::default(),
            search: Search::default(),
            editor: None,
            copied: None,
            save: None,
            wav: None,
            discard: false,
        }
    }

    pub fn busy(&self) -> bool {
        self.running || self.save.is_some()
    }
    pub fn select_file(&mut self, path: PathBuf) -> bool {
        if self.busy() || self.editor.is_some() {
            self.notice = "Заверши работу с текущим файлом и повтори открытие.".into();
            return false;
        }
        self.clear();
        // A replacement drops the old receiver. A late reply can never
        // populate another file's picker or reopen a locked session.
        self.media = Media::default();
        if !is_project(&path) && !is_subtitle(&path) {
            let input = path.clone();
            let (tx, rx) = mpsc::channel();
            self.media.pending = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(audio_tracks(&input));
            });
        }
        self.file = Some(path);
        true
    }

    pub fn poll_media(&mut self) -> bool {
        let Some(rx) = &self.media.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("Не удалось прочитать файл."),
        };
        self.media.pending = None;
        match result {
            Ok(streams) => {
                self.media.tracks = streams;
                if self.media.tracks.len() == 1 {
                    self.choose_track(Some(0));
                }
            }
            Err(error) => self.notice = error.into(),
        }
        true
    }

    pub fn choose_track(&mut self, index: Option<usize>) {
        if self.busy() || self.editor.is_some() || index == self.media.selected {
            return;
        }
        self.clear();
        self.media.selected = index.filter(|&i| i < self.media.tracks.len());
        if let Some(lang) = self.media.chosen().and_then(|t| t.language) {
            self.languages[0] = usize::from(lang == "en");
        }
    }

    pub fn can_import(&self) -> bool {
        self.file.is_some() && (self.archive() || self.subtitles() || self.media.chosen().is_some())
    }
    pub fn subtitles(&self) -> bool {
        self.mode == Mode::File && self.file.as_deref().is_some_and(is_subtitle)
    }
    pub fn archive(&self) -> bool {
        self.mode == Mode::File
            && self
                .file
                .as_deref()
                .is_some_and(dicktator_core::studio::is_project)
    }
    pub fn file_label(&self) -> Option<&str> {
        let path = self.file.as_deref()?;
        let name = path.file_name()?.to_str()?;
        if name.eq_ignore_ascii_case("session.dicktator")
            && let Some(parent) = path
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
        {
            return Some(parent);
        }
        Some(name)
    }
    pub fn reviewable(&self) -> bool {
        self.state.done
            && !self.running
            && self.state.duration_ms > 0
            && !self.subtitles()
            && self.state.restored.as_ref().is_none_or(|info| info.audio)
            && ((self.mode == Mode::File
                && (self.state.restored.is_some() || self.state.progress == Some(100)))
                || (self.mode == Mode::Record && self.state.folder.is_some()))
    }
    pub fn poll_waveform(&mut self) -> bool {
        if self.waveform.is_some() || !self.reviewable() {
            return false;
        }
        self.waveform = self
            .session
            .as_ref()
            .and_then(|session| session.studio.as_ref())
            .and_then(|studio| studio.waveform());
        self.waveform.is_some()
    }

    pub fn pause_playback(&mut self) {
        self.resume_after_drag = false;
        if let Some(player) = self.player.take() {
            self.position = player.position().min(self.state.duration_ms);
            super::PLAYBACK_STOP.replace(None);
        }
    }
    pub fn seek(&mut self, position: u64, play: bool) {
        self.pause_playback();
        if !self.reviewable() {
            return;
        }
        self.position = position.min(self.state.duration_ms);
        self.playback_error.clear();
        if !play {
            return;
        }
        let Some(studio) = self.session.as_ref().and_then(|s| s.studio.clone()) else {
            return;
        };
        if self.position == self.state.duration_ms {
            self.position = 0;
        }
        match Player::start(studio, self.position, self.solo) {
            Ok(player) => {
                super::PLAYBACK_STOP.replace(Some(player.stop.clone()));
                self.player = Some(player);
            }
            Err(message) => self.playback_error = message.into(),
        }
    }
    pub fn poll_player(&mut self) -> bool {
        let Some(player) = self.player.as_ref() else {
            return false;
        };
        self.position = player.position().min(self.state.duration_ms);
        let Some(result) = player.finished() else {
            return false;
        };
        self.pause_playback();
        match result {
            Ok(()) => self.position = 0,
            Err(error) => self.playback_error = error.into(),
        }
        true
    }
    pub fn capturing(&self) -> bool {
        self.running
            && !self.stopping
            && self.mode.streams()
            && self.session.as_ref().is_some_and(|s| s.studio.is_some())
    }
    pub fn choose_source(&mut self, lane: usize, source: Option<Source>) {
        if self.running || self.source[lane] == source {
            return;
        }
        self.source[lane] = source;
        self.gain[lane] = 100;
        self.muted[lane] = false;
    }

    fn initial_gain(&self) -> Vec<u16> {
        if !self.mode.streams() {
            return vec![];
        }
        self.source
            .iter()
            .enumerate()
            .filter(|(_, source)| source.is_some())
            .map(|(i, _)| if self.muted[i] { 0 } else { self.gain[i] })
            .collect()
    }

    pub fn mix(&mut self, lane: usize, percent: u16, muted: bool) {
        if !self.mode.streams()
            || self.save.is_some()
            || !(1..=200).contains(&percent)
            || !self.source.get(lane).is_some_and(Option::is_some)
        {
            return;
        }
        if self.running {
            let index = self.source[..lane].iter().flatten().count();
            let Some(studio) = self.session.as_ref().and_then(|s| s.studio.as_ref()) else {
                return;
            };
            if !self.capturing() || !studio.set_gain(index, if muted { 0 } else { percent }) {
                return;
            }
        }
        self.gain[lane] = percent;
        self.muted[lane] = muted;
        if muted {
            self.signal.levels[lane] = 0;
        }
    }
    pub fn translated(&self) -> bool {
        self.state.has_translation
    }
    pub fn search(&mut self, query: String) {
        if query == self.search.query {
            return;
        }
        self.search.query = query;
        self.search.pending = Some(Instant::now() + Duration::from_millis(110));
        if self.search.query.is_empty() {
            self.filter();
        }
    }
    pub fn filter(&mut self) {
        self.search.pending = None;
        self.search.page = 0;
        if let Some(studio) = self.session.as_ref().and_then(|s| s.studio.as_ref()) {
            self.search.matches = (!self.search.query.trim().is_empty())
                .then(|| studio.cue_indices(&self.search.query));
            self.result = self
                .search
                .transcript(studio, self.mode, &self.tracks, self.state.count);
        }
    }
    pub fn paged(&self) -> bool {
        self.mode != Mode::Text
            && self.state.done
            && self.editor.is_none()
            && self.search.pages(self.state.count) > 1
    }
    pub fn locate(&mut self) -> Option<usize> {
        if self.search.pending.is_some() {
            self.filter();
        }
        let studio = self.session.as_ref()?.studio.as_ref()?;
        let row = studio.nearest_row(self.position, self.solo, self.search.matches.as_deref())?;
        self.show_page(row / PAGE_SIZE);
        Some(row % PAGE_SIZE)
    }

    pub fn show_page(&mut self, page: usize) {
        if self.paged()
            && self.search.page != page
            && page < self.search.pages(self.state.count)
            && let Some(studio) = self.session.as_ref().and_then(|s| s.studio.as_ref())
        {
            self.search.page = page;
            self.result = self
                .search
                .transcript(studio, self.mode, &self.tracks, self.state.count);
        }
    }
    pub fn status(&self) -> &'static str {
        if self.stopping || self.state.finishing {
            return "Завершаю…";
        }
        if self.state.paused {
            return "Пауза";
        }
        if self.mode.streams() && !self.state.done && (!self.running || self.capturing()) {
            if self.source.iter().all(Option::is_none) {
                return "Нет источников";
            }
            if self
                .source
                .iter()
                .enumerate()
                .all(|(i, source)| source.is_none() || self.muted[i])
            {
                return if self.running && self.mode == Mode::Record {
                    "Запись без звука"
                } else {
                    "Всё заглушено"
                };
            }
        }
        if self.running {
            if self
                .session
                .as_ref()
                .and_then(|s| s.studio.as_ref())
                .is_none()
            {
                return if self.mode.streams() {
                    "Подключаю…"
                } else {
                    "Подготовка…"
                };
            }
            return match self.mode {
                Mode::Record => "Идёт запись",
                Mode::Live => "Слушаю",
                Mode::File if self.subtitles() && self.translate => "Перевожу…",
                Mode::File if self.archive() || self.subtitles() => "Открываю…",
                Mode::File => "Распознаю…",
                Mode::Text => "Перевожу…",
            };
        }
        if self.state.done {
            if self.state.error == "Обработка отменена" {
                return "Отменено";
            }
            if !self.state.error.is_empty() {
                return "Обработка прервана";
            }
            if self.mode == Mode::Record && self.state.folder.is_some() {
                "Запись завершена"
            } else {
                "Готово"
            }
        } else if self.mode == Mode::Record {
            "Готов к записи"
        } else {
            "Готов к работе"
        }
    }

    pub fn screen(&self, page: i32) -> Screen {
        Screen {
            page,
            compact: false,
            three: self.three,
            running: self.running,
            lanes: self.source.each_ref().map(Option::is_some),
            result: !self.result.plain.is_empty(),
            copy: self.state.count > 0,
            translation: self.translated(),
            export: !self.running && (self.state.count > 0 || self.state.folder.is_some()),
            review: self.reviewable(),
            wave_rows: self.waveform.as_ref().map_or(0, |rows| rows.len() as i32),
            expanded: self.search.expanded,
            editing: self.editor.is_some(),
            paged: self.paged(),
            archive: self.archive(),
            file_streams: self.mode == Mode::File && self.media.tracks.len() > 1,
            multi: self.tracks.len() > 1,
            clear: self.state.done && !self.busy(),
            message: !self.notice.text.is_empty() || !self.playback_error.is_empty(),
            wav_folder: self.notice.folder.is_some() && self.playback_error.is_empty(),
        }
    }

    pub fn detect_language(&mut self, text: &str) -> bool {
        if self.mode != Mode::Text || !self.automatic_language {
            return false;
        }
        let Some(source) = dicktator_core::translation::text_language(text) else {
            return false;
        };
        let selected = usize::from(source == "en");
        let changed = self.languages[0] != selected;
        self.languages[0] = selected;
        changed
    }

    pub fn start(
        &mut self,
        text: String,
        mics: &[super::audio::Device],
    ) -> Result<(), &'static str> {
        if self.busy() || self.editor.is_some() {
            return Ok(());
        }
        self.detect_language(&text);
        let mut sources = vec![];
        let mut tracks = vec![];
        if self.mode.streams() {
            for (i, source) in self.source.iter().enumerate() {
                let Some(source) = source else { continue };
                let name = match source {
                    Source::Mic(id) if id.is_empty() => "Системный микрофон".into(),
                    Source::Mic(id) => mics
                        .iter()
                        .find(|mic| &mic.id == id)
                        .map(|mic| mic.name.clone())
                        .ok_or("Микрофон недоступен. Обнови список устройств.")?,
                    Source::Speakers => "Звук Windows".into(),
                    Source::Application(app) => app.name.clone(),
                };
                tracks.push(Track {
                    name,
                    language: LANGUAGES[self.languages[i]].into(),
                });
                sources.push(source.clone());
            }
            if self.mode == Mode::Record && self.folder.is_none() {
                return Err("Выбери папку записи.");
            }
            settings::write("StudioMic", LANGUAGES[self.languages[0]]);
            settings::write("StudioApp", LANGUAGES[self.languages[1]]);
        } else {
            if self.mode == Mode::Text && text.trim().is_empty() {
                return Err("Введи текст для перевода.");
            }
            if self.mode == Mode::File && !self.can_import() {
                return Err("Выбери файл и укажи дорожку, если их несколько.");
            }
            let lang = LANGUAGES[self.languages[0]];
            settings::write(
                if self.mode == Mode::Text {
                    "StudioText"
                } else {
                    "StudioFile"
                },
                lang,
            );
            tracks.push(Track {
                name: if self.media.tracks.len() > 1
                    && let Some(stream) = self.media.chosen()
                {
                    &stream.label
                } else if self.subtitles() {
                    "Субтитры"
                } else if self.mode == Mode::File {
                    "Файл"
                } else {
                    "Текст"
                }
                .into(),
                language: lang.into(),
            });
        }
        settings::write(
            &format!("StudioTranslate{:?}", self.mode),
            if self.translate { "on" } else { "off" },
        );
        let config = Config {
            mode: self.mode,
            initial_gain: self.initial_gain(),
            tracks: tracks.clone(),
            translate: self.translate,
            input: self.file.clone(),
            audio_track: self.media.chosen().map(|t| t.id),
            output: self.folder.clone(),
            text,
        };
        let session = Session::open(config, sources)?;
        self.clear();
        self.tracks = tracks;
        self.session = Some(session);
        self.running = true;
        self.state.loading = true;
        Ok(())
    }

    pub fn pause(&mut self) {
        if self.running
            && !self.stopping
            && self.mode.streams()
            && let Some(studio) = self.session.as_ref().and_then(|s| s.studio.as_ref())
        {
            studio.pause(!self.state.paused);
            self.state = studio.snapshot();
        }
    }
    pub fn stop(&mut self) {
        if self.running && !self.stopping {
            self.stopping = true;
            if let Some(session) = &self.session {
                session.stop(self.mode.streams());
            }
        }
    }
    pub fn suspend(&mut self) {
        self.waveform = None;
        self.pause_playback();
        if let Some(editor) = &mut self.editor
            && editor.pending()
        {
            editor.cancel_suggestions();
            return;
        }
        self.search = Search::default();
        self.editor = None;
        self.file = None;
        self.media = Media::default();
        if self.busy() {
            self.discard = true;
            self.result.clear();
            self.stop();
        } else {
            self.clear();
        }
    }
    pub fn clear(&mut self) {
        if self.busy() {
            return;
        }
        self.pause_playback();
        self.position = 0;
        self.solo = None;
        self.waveform = None;
        self.playback_error.clear();
        self.session = None;
        self.search = Search::default();
        self.editor = None;
        self.stopping = false;
        self.state = Snapshot::default();
        self.signal = Signal::default();
        self.tracks.clear();
        self.result.clear();
        self.notice.clear();
        self.copied = None;
        self.discard = false;
    }

    pub fn text(&self, translated: bool) -> Option<String> {
        let s = self.session.as_ref()?.studio.as_ref()?.text(translated);
        (!s.is_empty()).then(|| s.replace('\n', "\r\n"))
    }

    pub fn export(&mut self, dir: PathBuf) {
        if self.busy() || self.state.count == 0 {
            return;
        }
        if let Some(session) = self.session.as_ref().and_then(|s| s.studio.clone()) {
            let (tx, rx) = mpsc::channel();
            self.save = Some(rx);
            thread::spawn(move || {
                let _ = tx.send(session.export(&dir));
            });
        }
    }

    pub fn export_wav(&mut self, dir: PathBuf) {
        if self.busy() || !self.reviewable() || self.editor.is_some() {
            return;
        }
        let Some(studio) = self.session.as_ref().and_then(|s| s.studio.clone()) else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let token = Arc::new(AudioExport::default());
        self.wav = Some(token.clone());
        self.save = Some(rx);
        self.notice.clear();
        self.playback_error.clear();
        let solo = self.solo;
        thread::spawn(move || {
            let _ = tx.send(token.run(&studio, &dir, solo));
        });
    }

    pub fn tick(&mut self) {
        if let Some(rx) = &self.save {
            let saved = match rx.try_recv() {
                Ok(saved) => saved,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("Не удалось сохранить результат."),
            };
            self.save = None;
            self.notice.clear();
            let wav = self.wav.take().is_some();
            match saved {
                Ok(path) if wav => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    self.notice.confirm(format!("WAV сохранён · {name}"));
                    self.notice.folder = Some(path);
                }
                Ok(_) if self.editor.is_some() => {
                    self.editor = None;
                    self.copied = None;
                    self.search = Search {
                        expanded: true,
                        ..Search::default()
                    };
                    if let Some(studio) = self.session.as_ref().and_then(|s| s.studio.as_ref()) {
                        self.state = studio.snapshot();
                        if let Some(name) = &self.state.revision {
                            self.notice.confirm(format!("Копия сохранена · {name}"));
                        }
                    }
                    self.filter();
                }
                Ok(path) => self.state.folder = Some(path),
                Err(error) => self.notice = error.into(),
            }
            if self.discard {
                self.clear();
            }
        }
        if !self.running {
            return;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let studio = match session.poll() {
            Ok(Some(studio)) => studio,
            Ok(None) => return,
            Err(error) => {
                self.state = Snapshot::default();
                if !self.stopping {
                    self.notice = error.into();
                }
                self.running = false;
                self.stopping = false;
                self.session = None;
                return;
            }
        };
        if self.stopping && !self.mode.streams() {
            studio.stop();
        }
        let next = studio.snapshot();
        let draft_changed = next.recent != self.state.recent
            || next.meters.len() != self.state.meters.len()
            || next
                .meters
                .iter()
                .zip(&self.state.meters)
                .any(|(a, b)| a.draft != b.draft || a.translated != b.translated);
        self.state = next;
        let state = &self.state;
        self.signal.paused = state.paused;
        self.signal.levels = [0; 3];
        if self.mode.streams() && !state.paused && !state.done {
            let mut meters = state.meters.iter();
            for (i, source) in self.source.iter().enumerate() {
                if source.is_some()
                    && let Some(m) = meters.next()
                {
                    self.signal.levels[i] = if self.muted[i] { 0 } else { m.level };
                }
            }
            self.signal.wave.rotate_left(1);
            self.signal.wave[79] = *self.signal.levels.iter().max().unwrap_or(&0);
        }
        if state.done {
            self.running = false;
            self.stopping = false;
            if self.discard {
                self.clear();
                return;
            }
            if let Some(info) = &state.restored {
                self.tracks.clone_from(&info.tracks);
                self.search.expanded = state.count > 0;
            }
            self.result = self
                .search
                .transcript(studio, self.mode, &self.tracks, state.count);
            if !state.error.is_empty() {
                if state.error != "Обработка отменена" {
                    self.notice = state.error.as_str().into();
                }
            } else if state.restored.as_ref().is_some_and(|r| r.recovery) {
                self.notice = "Запись восстановлена. Последние фразы могут отсутствовать.".into();
            } else if state.count == 0 {
                self.notice = if self.mode.streams() && state.meters.iter().all(|m| !m.active) {
                    "Нет звука. Проверь источник и разрешения.".into()
                } else {
                    "Речь не распознана. Проверь язык и уровень звука.".into()
                };
            } else if self.mode.streams() {
                let quiet = self
                    .tracks
                    .iter()
                    .zip(&state.meters)
                    .filter(|(_, m)| !m.active)
                    .map(|(track, _)| track.name.clone())
                    .collect::<Vec<_>>();
                if !quiet.is_empty() {
                    self.notice = format!("Без звука · {}", quiet.join(", ")).as_str().into();
                }
            }
        } else if !self.discard && draft_changed {
            self.result =
                Transcript::from_cues(self.mode, &self.tracks, &state.recent, &state.meters);
        }
    }

    pub fn captions(&self) -> (String, String, bool) {
        let state = &self.state;
        if state.paused {
            return ("Пауза".into(), String::new(), false);
        }
        let open = state
            .meters
            .iter()
            .filter(|m| !m.draft.is_empty())
            .collect::<Vec<_>>();
        let (a, b) = if !open.is_empty() {
            (
                open.iter()
                    .map(|m| m.draft.as_str())
                    .collect::<Vec<_>>()
                    .join("  ·  "),
                open.iter()
                    .map(|m| m.translated.as_str())
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>()
                    .join("  ·  "),
            )
        } else if let Some(cue) = state.recent.last()
            && state.duration_ms < cue.end + 6500
        {
            (cue.original.clone(), cue.translated.clone())
        } else {
            return (
                if state.loading {
                    "Подготовка…"
                } else {
                    "Ожидаю речь…"
                }
                .into(),
                String::new(),
                true,
            );
        };
        (suffix(&a, 250).into(), suffix(&b, 250).into(), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges_and_filtered_rows_keep_absolute_positions() {
        let mut search = Search::default();
        assert_eq!(search.pages(0), 0);
        assert_eq!(search.pages(200), 1);
        assert_eq!(search.pages(50_000), 250);
        assert_eq!(search.ranges(201), ["1–200 из 201", "201–201 из 201"]);
        search.page = 249;
        assert_eq!(search.original(199, 50_000), Some(49_999));
        search.page = 1;
        search.matches = Some((1..=401).step_by(2).collect());
        assert_eq!(search.count(430), 201);
        assert_eq!(search.pages(430), 2);
        assert_eq!(search.original(0, 430), Some(401));
        assert_eq!(search.original(1, 430), None);
    }

    #[test]
    fn initial_mix_follows_active_sources_and_resets_only_changed_lanes() {
        let mut job = Project::new(Mode::Record);
        job.mix(0, 50, true);
        assert_eq!(job.status(), "Всё заглушено");
        job.choose_source(1, Some(Source::Speakers));
        job.mix(1, 125, false);
        assert_eq!(job.initial_gain(), [0, 125]);
        job.clear();
        assert_eq!(job.initial_gain(), [0, 125]);
        job.choose_source(0, None);
        assert_eq!(job.initial_gain(), [125]);
        job.choose_source(0, Some(Source::Mic(String::new())));
        assert_eq!(job.initial_gain(), [100, 125]);
        assert!(Project::new(Mode::File).initial_gain().is_empty());
    }
    #[test]
    fn single_stream_uses_its_language_and_only_complete_imports_offer_playback() {
        let mut job = Project::new(Mode::File);
        let (tx, rx) = mpsc::channel();
        job.languages[0] = 0;
        job.media.pending = Some(rx);
        tx.send(Ok(vec![MediaTrack {
            id: 9,
            label: "Audio".into(),
            language: Some("en"),
        }]))
        .unwrap();
        assert!(job.poll_media());
        assert_eq!(job.media.chosen().unwrap().id, 9);
        assert_eq!(LANGUAGES[job.languages[0]], "en");
        job.state.duration_ms = 100;
        job.state.done = true;
        assert!(!job.reviewable());
        job.state.progress = Some(100);
        assert!(job.reviewable());
    }
    #[test]
    fn media_selection_keeps_container_ids_and_clears_after_lock() {
        let mut job = Project::new(Mode::File);
        job.file = Some("recording.mkv".into());
        job.media.tracks = vec![
            MediaTrack {
                id: 5,
                label: "A".into(),
                language: Some("ru"),
            },
            MediaTrack {
                id: 17,
                label: "B".into(),
                language: Some("en"),
            },
        ];
        assert!(!job.can_import());
        job.choose_track(Some(1));
        assert!(job.can_import());
        assert_eq!(job.media.chosen().unwrap().id, 17);
        assert_eq!(LANGUAGES[job.languages[0]], "en");
        job.choose_track(Some(0));
        assert_eq!(LANGUAGES[job.languages[0]], "ru");
        job.suspend();
        assert!(job.media.tracks.is_empty());
        assert!(!job.can_import());
    }
    use dicktator_core::studio::Cue;
    #[test]
    fn elapsed_time_does_not_wrap_at_one_hour() {
        assert_eq!(timestamp(3_661_999), "01:01:01");
        assert_eq!(timestamp(360_000_001), "100:00:00");
    }
    #[test]
    fn transcript_preserves_timestamp_and_both_languages() {
        let cues = [Cue {
            start: 3020,
            end: 4999,
            track: 0,
            original: "Hi".into(),
            translated: "Привет".into(),
        }];
        let tracks = [
            Track {
                name: "One".into(),
                language: "en".into(),
            },
            Track {
                name: "Two".into(),
                language: "ru".into(),
            },
        ];
        assert_eq!(
            Transcript::from_cues(Mode::Live, &tracks, &cues, &[]).plain,
            "00:00:03\tOne\nHi\nПривет"
        );
        assert_eq!(
            Transcript::from_cues(Mode::Text, &tracks[..1], &cues, &[]).plain,
            "Привет"
        );
    }
}

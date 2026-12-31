//! Per-tab state is independent. One stream group may use capture devices,
//! while translation and import can each run concurrently without opening one.
use super::{
    audio::{Device, Source},
    discovery::Discovery,
    files,
    layout::{self, *},
    loopback, paint,
    project::{Project, timestamp},
    settings, target,
    transcript::Marker,
    ui::Ui,
};
use dicktator_core::studio::Mode;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use windows_sys::Win32::UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*};

struct Choice {
    source: Option<Source>,
    label: String,
}

#[derive(Default)]
struct Rendered {
    text: String,
    interactive: bool,
    current: Vec<Marker>,
    time: String,
    status: String,
    progress: String,
    caption: Option<(String, String, bool)>,
}

impl Rendered {
    fn playhead(&mut self, ui: &Ui, job: &Project) {
        if !self.interactive {
            return;
        }
        if job.position == 0 && job.player.is_none() {
            if !self.current.is_empty() {
                ui.highlight(&self.current, &[]);
                self.current.clear();
            }
            return;
        }
        let active = || job.result.active(job.position, job.solo);
        if !active().eq(self.current.iter().copied()) {
            let next = active().collect::<Vec<_>>();
            ui.highlight(&self.current, &next);
            self.current = next;
        }
    }
}

pub struct Workspace {
    pub page: i32,
    compact: bool,
    studio_page: i32,
    jobs: Vec<Project>,
    discovery: Discovery,
    mics: Vec<Device>,
    apps: Vec<loopback::Application>,
    choices: [Vec<Choice>; 3],
    rendered: Rendered,
    copied_at: Option<Instant>,
    hidden_for_lock: bool,
    pending_display: bool,
}

impl Workspace {
    pub fn new(ui: &Ui) -> Self {
        let mut s = Self {
            page: DICTATION,
            compact: true,
            studio_page: RECORD,
            jobs: Vec::new(),
            discovery: Discovery::default(),
            mics: vec![],
            apps: vec![],
            choices: Default::default(),
            rendered: Rendered::default(),
            copied_at: None,
            hidden_for_lock: false,
            pending_display: false,
        };
        // Dictation needs no process list, audio sessions or translation models.
        s.render(ui, true);
        s
    }

    // Ordinary dictation never needs project preferences or a known-folder
    // lookup. Initialise the four independent jobs at the first Studio entry.
    fn prepare(&mut self, page: i32) {
        if self.jobs.is_empty() {
            self.jobs = [Mode::Record, Mode::Live, Mode::File, Mode::Text]
                .map(Project::new)
                .into();
        }
        if page == RECORD && self.jobs[0].folder.is_none() {
            self.jobs[0].folder = files::music();
        }
    }

    pub fn busy(&self) -> bool {
        self.jobs.iter().any(Project::busy)
    }
    pub fn timer_needed(&self) -> bool {
        self.busy()
            || self.copied_at.is_some()
            || (!self.hidden_for_lock
                && self.jobs.get(self.index()).is_some_and(|job| {
                    job.waveform.is_none() && job.reviewable() && job.session.is_some()
                }))
            || self.jobs.iter().any(|j| {
                j.player.is_some()
                    || j.search.pending.is_some()
                    || j.media.probing()
                    || j.translating_gaps()
            })
    }
    // Capture and recognition have their own clocks. Only the UI consumes
    // snapshots. Keep captions, media setup and playback responsive when
    // a window is hidden, but skip redundant work during a long recording.
    pub fn refresh_interval(&self, presented: bool) -> u32 {
        if !self.timer_needed() {
            return 0;
        }
        let interactive = self.jobs.iter().enumerate().any(|(index, j)| {
            j.player.is_some()
                || j.search.pending.is_some()
                || j.media.probing()
                || j.translating_gaps()
                || j.save.is_some()
                || (presented && index == self.index() && j.reviewable() && j.waveform.is_none())
                || j.stopping
                || (j.running
                    && (j.floating
                        || (presented && index == self.index())
                        || j.mode.streams() && !j.capturing()))
        });
        if interactive || presented && self.copied_at.is_some() {
            100
        } else {
            400
        }
    }
    pub fn restore(&mut self, ui: &Ui) {
        if self.pending_display && ui.presented() {
            self.render(ui, true);
        }
        self.discover(ui, false);
    }

    pub fn streaming(&self) -> bool {
        self.jobs.iter().take(2).any(|p| p.running)
    }
    pub fn translating_selection(&self) -> bool {
        self.jobs
            .get(self.index())
            .is_some_and(Project::translating_gaps)
    }
    pub fn can_pause(&self) -> bool {
        self.jobs.iter().take(2).any(Project::capturing)
    }
    fn active(&self) -> Option<usize> {
        self.jobs.iter().position(|p| p.running)
    }
    pub fn paused(&self) -> bool {
        self.active().is_some_and(|i| self.jobs[i].state.paused)
    }
    pub fn status(&self) -> Option<&'static str> {
        self.active().map(|i| self.jobs[i].status())
    }
    fn index(&self) -> usize {
        (self.page - RECORD) as usize
    }

    pub fn stop_playback(&mut self, ui: &Ui) {
        if self.jobs.iter().any(|job| job.player.is_some()) {
            for job in &mut self.jobs {
                job.pause_playback();
            }
            self.render(ui, true);
        }
    }
    pub fn finish_for_quit(&mut self) {
        for job in &mut self.jobs {
            // Uncommitted edits have been explicitly discarded. Keep drafts
            // being saved until the writer reports success.
            if job.save.is_none() {
                job.editor = None;
            }
            job.pause_playback();
            job.stop();
        }
    }
    // A native multiline control can have newer text than the last queued
    // EN_CHANGE. Snapshot it before changing pages or checking for edits.
    fn read_editor(&mut self, ui: &Ui) {
        let index = self.index();
        let screen = layout::get().screen;
        if !self.hidden_for_lock
            && screen.editing
            && screen.page == self.page
            && let Some(job) = self.jobs.get_mut(index)
            && !job.busy()
            && !job.translating_gaps()
            && let Some(editor) = &mut job.editor
        {
            editor.read(ui);
        }
    }
    pub fn show_unsaved(&mut self, ui: &Ui) -> bool {
        self.read_editor(ui);
        let pending = self
            .jobs
            .iter()
            .position(|job| !job.busy() && job.editor.as_ref().is_some_and(|e| e.pending()));
        let Some(i) = pending else { return false };
        if self.hidden_for_lock {
            return true;
        }
        self.select(RECORD + i as i32, ui);
        ui.show();
        true
    }
    pub fn confirm_quit(&mut self, ui: &Ui) -> bool {
        use windows_sys::core::w;
        if !self.show_unsaved(ui) {
            return true;
        }
        unsafe {
            MessageBoxW(
                ui.main,
                w!(
                    "Выйти без сохранения правок?\nНесохранённые изменения расшифровок будут потеряны."
                ),
                w!("DickTator"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
            ) == IDYES
        }
    }
    pub fn suspend(&mut self, ui: &Ui) {
        if self.hidden_for_lock {
            return;
        }
        self.read_editor(ui);
        self.hidden_for_lock = true;
        self.discovery = Discovery::default();
        self.apps.clear();
        self.mics.clear();
        for list in &mut self.choices {
            list.clear();
        }
        for job in &mut self.jobs {
            job.suspend();
        }
        ui.hide_captions();
        for id in [
            TYPED, ORIGINAL, TRANS, QUERY, RESULT, MESSAGE, SPEAKER, SUBTITLE, FOLDER, CHOOSE,
        ] {
            ui.title(id, "");
        }
        for id in FIRST_WAVE..=LAST_WAVE {
            ui.title(id, "");
        }
        for id in [SOLO, AUDIO_STREAM, INPUT, FIRST_APP, SECOND_APP] {
            ui.choices(id, &[]);
        }
        paint::update_waveform(ui.main, None, None, 0);
        self.rendered = Rendered::default();
    }

    pub fn resume(&mut self, ui: &Ui) -> bool {
        if !std::mem::take(&mut self.hidden_for_lock) {
            return false;
        }
        self.render(ui, true);
        true
    }

    pub fn show_compact(&mut self, ui: &Ui) {
        self.switch(DICTATION, true, ui);
    }

    pub fn show_studio(&mut self, ui: &Ui) {
        let target = self
            .active()
            .map_or(self.studio_page, |i| RECORD + i as i32);
        self.select(target, ui);
    }

    pub fn select(&mut self, page: i32, ui: &Ui) {
        self.switch(page, false, ui);
    }

    fn switch(&mut self, page: i32, compact: bool, ui: &Ui) {
        if !(RECORD..=DICTATION).contains(&page) {
            return;
        }
        if !compact && !ui.prepare_studio(page) {
            return;
        }
        self.read_editor(ui);
        if page != DICTATION {
            self.prepare(page);
        }
        if self.page != page {
            ui.title(ORIGINAL, "");
            ui.title(TRANS, "");
            for job in &mut self.jobs {
                job.pause_playback();
            }
        }
        self.page = page;
        self.compact = compact;
        if !compact && page != DICTATION {
            self.studio_page = page;
        }
        if !self.rendered.text.is_empty() {
            ui.title(RESULT, "");
            self.rendered.text.clear();
        }
        self.render(ui, true);
        self.discover(ui, false);
        let field = match page {
            TEXT => TYPED,
            DICTATION => super::ui::TEST,
            _ => page,
        };
        unsafe {
            SetFocus(GetDlgItem(ui.main, field));
        }
    }

    pub fn discover(&mut self, ui: &Ui, refresh: bool) {
        if self.hidden_for_lock || !matches!(self.page, RECORD | LIVE | DICTATION) {
            return;
        }
        let apps = self.page != DICTATION;
        if !apps || !self.jobs[self.index()].running {
            self.discovery.start(ui.main, apps, refresh);
        }
    }

    pub fn devices_ready(&mut self, ui: &mut Ui, selected: &str) {
        // Don't replace a list while the user is choosing from it. A close-up
        // notification retries after the selection has been committed.
        if self.hidden_for_lock
            || [super::ui::MIC, INPUT, FIRST_APP, SECOND_APP]
                .into_iter()
                .any(|id| unsafe {
                    SendDlgItemMessageW(ui.main, id, CB_GETDROPPEDSTATE, 0, 0) != 0
                })
        {
            return;
        }
        let Some(snapshot) = self.discovery.take(ui.main) else {
            return;
        };
        let mut changed = false;
        if let Some(devices) = snapshot.mics {
            changed |= devices != self.mics;
            self.mics = devices;
            ui.set_devices(self.mics.clone(), selected, false);
        }
        if let Some(apps) = snapshot.apps {
            changed |= apps != self.apps;
            self.apps = apps;
        }
        if changed && matches!(self.page, RECORD | LIVE) && !self.jobs[self.index()].running {
            self.populate(ui);
        }
    }

    fn populate(&mut self, ui: &Ui) {
        let job = &self.jobs[self.index()];
        if !job.mode.streams() {
            return;
        }
        for n in 0..3 {
            let list = &mut self.choices[n];
            list.clear();
            if n == 0 {
                list.push(Choice {
                    source: None,
                    label: "Микрофон выключен".into(),
                });
                list.push(Choice {
                    source: Some(Source::Mic(String::new())),
                    label: "Системный микрофон".into(),
                });
                list.extend(self.mics.iter().map(|m| Choice {
                    source: Some(Source::Mic(m.id.clone())),
                    label: m.name.clone(),
                }));
            } else {
                let hint = if !loopback::supported() {
                    "Системный звук выключен"
                } else if self.apps.is_empty() {
                    "Включи звук и обнови список"
                } else {
                    "Выбрать приложение"
                };
                list.push(Choice {
                    source: None,
                    label: hint.into(),
                });
                list.extend(self.apps.iter().map(|app| Choice {
                    source: Some(Source::Application(app.clone())),
                    label: app.name.clone(),
                }));
                if n == 1 {
                    list.push(Choice {
                        source: Some(Source::Speakers),
                        label: "Весь звук Windows".into(),
                    });
                }
            }
            let current = &job.source[n];
            let i = list
                .iter()
                .position(|item| &item.source == current)
                .unwrap_or_else(|| {
                    let name = match current {
                        Some(Source::Application(a)) => format!("Недоступно · {}", a.name),
                        _ => "Источник недоступен".into(),
                    };
                    list.push(Choice {
                        source: current.clone(),
                        label: name,
                    });
                    list.len() - 1
                });
            let id = INPUT + n as i32;
            ui.choices(
                id,
                &list.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(),
            );
            ui.select(id, i);
        }
    }

    pub fn file(&mut self, file: PathBuf, ui: &Ui) -> bool {
        if !ui.prepare_studio(FILE) {
            return false;
        }
        self.prepare(FILE);
        let job = &mut self.jobs[(FILE - RECORD) as usize];
        let accepted = job.select_file(file);
        self.select(FILE, ui);
        accepted
    }

    pub fn move_page(&mut self, ui: &Ui, forward: bool) {
        let i = self.index();
        if let Some(job) = self.jobs.get_mut(i) {
            let page = job.search.page;
            job.show_page(if forward {
                page + 1
            } else {
                page.saturating_sub(1)
            });
            self.render(ui, true);
        }
    }

    pub fn action(&mut self, ui: &Ui, id: i32, notification: u32) {
        match id {
            RECORD..=DICTATION => {
                self.select(id, ui);
                return;
            }
            TRAY_STOP | TRAY_PAUSE | CAP_PAUSE | CAP_STOP | CAP_CLOSE => {
                if let Some(i) = self.active() {
                    let job = &mut self.jobs[i];
                    match id {
                        CAP_PAUSE | TRAY_PAUSE => job.pause(),
                        CAP_CLOSE => job.floating = false,
                        _ => job.stop(),
                    }
                    self.render(ui, true);
                }
                return;
            }
            _ => {}
        }
        if self.page == DICTATION {
            return;
        }
        let i = self.index();
        let capturing = self.streaming();
        let job = &mut self.jobs[i];
        if job.editor.is_some() {
            match id {
                ORIGINAL | TRANS => {
                    if notification == EN_CHANGE && !job.busy() && !job.translating_gaps() {
                        if let Some(editor) = &mut job.editor {
                            editor.read(ui);
                        }
                    } else if matches!(notification, EN_SETFOCUS | EN_KILLFOCUS) {
                        ui.repaint();
                    }
                    return;
                }
                PLAY | SOLO | SEEK | START_SCRUB | CANCEL_SCRUB => {}
                _ => {
                    if job.editor_action(ui, id, capturing) {
                        self.render(ui, true);
                        if matches!(id, PREVIOUS | NEXT | RESET_PHRASE) {
                            ui.focus_text(ORIGINAL);
                        }
                    }
                    return;
                }
            }
        }
        match id {
            PAGE_RANGE if notification == CBN_SELCHANGE => {
                if let Some(page) = ui.selection(PAGE_RANGE) {
                    job.show_page(page);
                }
            }
            LOCATE if job.search.expanded && job.reviewable() => {
                let row = job.locate();
                self.render(ui, true);
                if let Some(row) = row {
                    ui.reveal(&self.jobs[i].result, row);
                } else {
                    ui.title(MATCHES, "Нет фраз");
                }
                return;
            }
            EDIT => {
                let selected = ui.selected_phrase(&job.result);
                if job.enter_editor(selected) {
                    self.render(ui, true);
                    ui.focus_text(ORIGINAL);
                }
                return;
            }
            START | PROCESS if job.search.expanded => return,
            START | PROCESS if job.running => job.stop(),
            PAUSE => job.pause(),
            EXPAND | FIND
                if !job.running
                    && job.mode != Mode::Text
                    && (job.state.count > 0 || job.reviewable()) =>
            {
                let expand = id == FIND || !job.search.expanded;
                job.search.expanded = expand;
                if !expand {
                    job.search(String::new());
                }
                self.render(ui, true);
                if expand {
                    ui.focus_query();
                } else {
                    unsafe {
                        SetFocus(GetDlgItem(ui.main, EXPAND));
                    }
                }
                return;
            }
            QUERY if notification == EN_CHANGE && job.search.expanded => {
                let term = ui.read(QUERY);
                if term == job.search.query {
                    return;
                }
                job.search(term);
                if job.search.pending.is_some() {
                    return;
                }
            }
            RESET_QUERY if job.search.expanded => {
                job.search(String::new());
                self.render(ui, true);
                ui.focus_query();
                return;
            }
            PLAY | CUE if job.reviewable() && capturing => {
                job.playback_error =
                    "Чтобы прослушать запись, сначала останови захват звука.".into();
            }
            PLAY if job.reviewable() => {
                if job.player.is_some() {
                    job.pause_playback();
                } else {
                    job.seek(job.position, true);
                }
            }
            START_SCRUB if job.reviewable() => {
                let playing = job.player.is_some();
                job.pause_playback();
                job.resume_after_drag = playing;
            }
            CANCEL_SCRUB => job.resume_after_drag = false,
            FIRST_WAVE..=LAST_WAVE
                if job.reviewable() && job.wav.is_none() && job.search.expanded =>
            {
                let i = (id - FIRST_WAVE) as usize;
                if i < job.tracks.len() {
                    job.solo = (job.solo != Some(i)).then_some(i);
                    job.seek(job.position, !capturing && job.player.is_some());
                }
            }
            BACK_FIVE | FORWARD_FIVE if job.reviewable() => {
                let time = if id == BACK_FIVE {
                    job.position.saturating_sub(5000)
                } else {
                    job.position.saturating_add(5000)
                };
                job.seek(
                    time,
                    !capturing && job.player.is_some() && time < job.state.duration_ms,
                );
            }
            SEEK if job.reviewable() => {
                let position = job
                    .state
                    .duration_ms
                    .saturating_mul(u64::from(notification.min(10_000)))
                    / 10_000;
                let resume = std::mem::take(&mut job.resume_after_drag) || job.player.is_some();
                job.seek(
                    position,
                    !capturing && resume && position < job.state.duration_ms,
                );
            }
            WAV_FOLDER if job.notice.folder.is_some() => {
                if let Some(folder) = &job.notice.folder
                    && !files::open_folder(ui.main, folder)
                {
                    job.notice = "Не удалось открыть папку WAV.".into();
                }
            }
            SAVE_WAV if job.reviewable() => {
                if let Some(wav) = &job.wav {
                    wav.cancel();
                } else if !job.busy()
                    && let Ok(path) = files::choose(ui.main, true)
                {
                    job.export_wav(path);
                }
            }
            SOLO if notification == CBN_SELCHANGE && job.reviewable() && job.wav.is_none() => {
                if let Some(index) = ui.selection(SOLO).filter(|&n| n <= job.tracks.len()) {
                    job.solo = index.checked_sub(1);
                    job.seek(job.position, job.player.is_some());
                }
            }
            CUE if job.reviewable() => {
                if let Some(ms) = job.result.timestamp_at(notification) {
                    job.seek(ms, true);
                } else {
                    return;
                }
            }
            GAIN..=LAST_GAIN if job.capturing() || !job.busy() => {
                let lane = (id - GAIN) as usize;
                if let Some(percent) = ui.gain(id, job.gain[lane]) {
                    job.mix(lane, percent, job.muted[lane]);
                }
            }
            MUTE..=LAST_MUTE if job.capturing() || !job.busy() => {
                let lane = (id - MUTE) as usize;
                job.mix(lane, job.gain[lane], ui.checked(id));
            }
            FLOAT => job.floating = ui.checked(FLOAT),
            COPY_ORIGINAL | COPY_TRANSLATED => {
                let translated = id == COPY_TRANSLATED;
                if let Some(text) = job.text(translated) {
                    if target::copy(ui.main, &text) {
                        job.copied = Some(translated);
                        self.copied_at = Some(Instant::now());
                    } else {
                        job.notice = "Буфер обмена занят. Попробуй ещё раз.".into();
                    }
                }
            }
            _ if job.busy() => return,
            START | PROCESS => {
                if job.mode.streams() && capturing {
                    job.notice = "Сначала останови запись на другой вкладке.".into();
                } else {
                    let text = if job.mode == Mode::Text {
                        ui.read(TYPED)
                    } else {
                        String::new()
                    };
                    job.pause_playback();
                    if let Err(e) = job.start(text, &self.mics) {
                        job.notice = e.into();
                    }
                    if job.running && job.mode.streams() {
                        let token = job.session.as_ref().map(|s| s.stop.clone());
                        super::CAPTURE_STOP.replace(token);
                    }
                }
            }
            REFRESH => {
                self.discover(ui, true);
                return;
            }
            ADD => {
                job.three = true;
                self.render(ui, true);
                self.discover(ui, true);
                return;
            }
            INPUT..=SECOND_APP if notification == CBN_SELCHANGE => {
                let lane = (id - INPUT) as usize;
                if let Some(choice) = ui.selection(id).and_then(|n| self.choices[lane].get(n)) {
                    job.choose_source(lane, choice.source.clone());
                    if choice.source == Some(Source::Speakers) {
                        job.choose_source(2, None);
                        job.three = false;
                    }
                    job.notice.clear();
                }
            }
            FIRST_LANG..=LAST_LANG => {
                job.languages[((id - FIRST_LANG) / 2) as usize] = (id % 2) as usize;
            }
            REMOVE..=LAST_REMOVE => {
                let lane = (id - REMOVE) as usize;
                let source = if lane == 0 && job.source[0].is_none() {
                    Some(Source::Mic(String::new()))
                } else {
                    None
                };
                job.choose_source(lane, source);
                if lane == 2 {
                    job.three = false;
                }
                job.notice.clear();
            }
            FOLDER => {
                if let Ok(path) = files::choose(ui.main, true) {
                    if let Some(s) = path.to_str() {
                        settings::write("StudioDirectory", s);
                    }
                    job.folder = Some(path);
                    job.notice.clear();
                }
            }
            EXPORT => {
                if let Some(dir) = &job.state.folder {
                    if !files::open_folder(ui.main, dir) {
                        job.notice = "Не удалось открыть папку.".into();
                    }
                } else if let Ok(path) = files::choose(ui.main, true) {
                    job.export(path);
                }
            }
            TRANSLATE => job.translate = ui.checked(TRANSLATE),
            AUDIO_STREAM if notification == CBN_SELCHANGE && self.page == FILE => {
                job.choose_track(ui.selection(AUDIO_STREAM).and_then(|i| i.checked_sub(1)));
            }
            CHOOSE => {
                if let Ok(file) = files::choose(ui.main, false) {
                    self.file(file, ui);
                    return;
                }
            }
            SOURCE_RU | SOURCE_EN => job.languages[0] = (id == SOURCE_EN) as usize,
            AUTO_LANGUAGE if self.page == TEXT => {
                job.automatic_language = ui.checked(AUTO_LANGUAGE);
                if job.detect_language(&ui.read_prefix(TYPED, 4096)) {
                    job.clear();
                }
            }
            SWAP => {
                let translation = job.text(true);
                if translation.is_none() {
                    job.automatic_language = false;
                }
                job.languages[0] ^= 1;
                job.clear();
                if let Some(text) = translation {
                    ui.title(TYPED, &text);
                }
            }
            CLEAR_TYPED => {
                job.clear();
                ui.title(TYPED, "");
            }
            TYPED | QUERY if matches!(notification, EN_SETFOCUS | EN_KILLFOCUS) => {
                ui.repaint();
                return;
            }
            TYPED if notification == EN_CHANGE && self.page == TEXT => {
                ui.enable(CLEAR_TYPED, !ui.read_prefix(TYPED, 1).is_empty());
                let changed =
                    job.automatic_language && job.detect_language(&ui.read_prefix(TYPED, 4096));
                if !changed && !job.state.done && job.notice.text.is_empty() {
                    return;
                }
                job.clear();
            }
            CLEAR_RESULT => job.clear(),
            _ => return,
        }
        self.render(ui, true);
    }

    pub fn tick(&mut self, ui: &Ui) {
        let mut changed = false;
        let mut repaint = false;
        if self
            .copied_at
            .is_some_and(|t| t.elapsed() >= Duration::from_millis(1700))
        {
            for job in &mut self.jobs {
                job.copied = None;
            }
            self.copied_at = None;
            changed = true;
        }
        let i = self.index();
        for (index, job) in self.jobs.iter_mut().enumerate() {
            if !self.hidden_for_lock && index == i && job.poll_waveform() {
                changed = true;
            }
            if job.poll_translation() && index == i {
                changed = true;
            }
            if job.poll_media() && index == i {
                changed = true;
            }
            if job
                .search
                .pending
                .is_some_and(|when| Instant::now() >= when)
            {
                job.filter();
                changed |= index == i;
            }
            if job.player.is_some() {
                changed |= job.poll_player();
                if index == i {
                    ui.position(job.position, job.state.duration_ms);
                    self.rendered.playhead(ui, job);
                }
            }
            if job.busy() {
                let before = job.screen(self.page);
                let capturing = job.capturing();
                job.tick();
                if !job.busy()
                    || (index == i
                        && (before != job.screen(self.page) || capturing != job.capturing()))
                {
                    changed = true;
                }
                if index == i || job.mode.streams() {
                    repaint = true;
                }
            }
        }
        if changed || repaint {
            if ui.presented() {
                self.render(ui, changed || self.pending_display);
            } else if !self.hidden_for_lock {
                self.overlay(ui);
                self.pending_display = true;
            }
        }
    }

    fn overlay(&mut self, ui: &Ui) {
        let stream = self.jobs.iter().take(2).find(|j| j.running);
        if stream.is_none() {
            super::CAPTURE_STOP.replace(None);
        }
        let caption = stream.filter(|j| j.floating && j.capturing()).map(|j| {
            let (a, b, waiting) = j.captions();
            paint::panel::signal(
                ui.caption,
                if waiting { Some(&j.signal.wave) } else { None },
                j.mode == Mode::Record && !j.state.paused,
            );
            (a, b, j.state.paused)
        });
        if caption != self.rendered.caption {
            if let Some((a, b, paused)) = &caption {
                ui.captions(a, b, *paused);
            } else {
                ui.hide_captions();
            }
            self.rendered.caption = caption;
        }
    }

    pub fn restyle(&mut self, ui: &mut Ui) {
        self.read_editor(ui);
        let view = (!self.rendered.text.is_empty()).then(|| ui.transcript_view());
        ui.style();
        self.rendered.text.clear();
        self.render(ui, true);
        if let Some(view) = view {
            ui.restore_transcript_view(view);
        }
    }

    fn render(&mut self, ui: &Ui, full: bool) {
        if self.hidden_for_lock {
            return;
        }
        self.pending_display = false;
        self.overlay(ui);
        let active = self.active().map_or(0, |i| RECORD + i as i32);
        if self.page == DICTATION {
            if full {
                paint::update_waveform(ui.main, None, None, 0);
                ui.title(TITLE, "Диктовка");
                layout::apply(
                    ui.main,
                    Screen {
                        page: DICTATION,
                        compact: self.compact,
                        ..Default::default()
                    },
                    false,
                );
                paint::update_signal(
                    ui.main,
                    paint::Signal {
                        active,
                        ..Default::default()
                    },
                );
                ui.refresh_editor();
            }
            return;
        }
        if full {
            self.populate(ui);
        }
        let job = &self.jobs[self.index()];
        if full {
            if (job.reviewable() || job.paged() || job.search.expanded || job.editor.is_some())
                && !ui.prepare_review()
            {
                return;
            }
            paint::update_waveform(
                ui.main,
                job.waveform.as_ref(),
                job.solo,
                job.state.duration_ms,
            );
            controls(ui, job);
            if let Some(editor) = &job.editor {
                editor.render(ui, job);
            } else if layout::get().screen.editing {
                ui.title(ORIGINAL, "");
                ui.title(TRANS, "");
            }
        }
        let cache = &mut self.rendered;
        if let Some(wav) = &job.wav {
            ui.title(SAVE_WAV, &format!("Стоп {}%", wav.progress()));
        }
        if job.mode.streams() {
            let time = timestamp(job.state.duration_ms);
            if full || time != cache.time {
                ui.title(CLOCK, &time);
                cache.time = time;
            }
            let status = job.status();
            if full || cache.status != status {
                ui.title(ACTIVITY, status);
                cache.status = status.into();
            }
        } else {
            let progress = if job.running {
                job.state
                    .progress
                    .map_or_else(|| job.status().into(), |v| format!("{v}%"))
            } else {
                String::new()
            };
            if full || cache.progress != progress {
                ui.title(PROGRESS, &progress);
                cache.progress = progress;
            }
        }
        if job.result.plain != cache.text || job.reviewable() != cache.interactive {
            cache.current.clear();
            cache.interactive = job.reviewable();
            if !job.result.plain.is_empty() {
                ui.result(&job.result, job.running, cache.interactive);
            } else if !cache.text.is_empty() {
                ui.title(RESULT, "");
            }
            cache.text.clone_from(&job.result.plain);
        }
        cache.playhead(ui, job);
        let screen = job.screen(self.page);
        if layout::get().screen != screen {
            layout::apply(ui.main, screen, false);
        }
        let signal = paint::Signal {
            active,
            confirmed: job.notice.success && job.playback_error.is_empty(),
            ..job.signal
        };
        paint::update_signal(ui.main, signal);
    }
}

fn controls(ui: &Ui, job: &Project) {
    let mode = job.mode;
    let title = match mode {
        Mode::Record => "Запись",
        Mode::Live => "Субтитры",
        Mode::File => "Файлы",
        Mode::Text => "Перевод",
    };
    ui.title(TITLE, title);
    if mode == Mode::File
        && job.search.expanded
        && let Some(name) = job.file_label()
    {
        ui.title(
            SUBTITLE,
            &format!("{name}  ·  {}", timestamp(job.state.duration_ms)),
        );
    } else {
        ui.title(SUBTITLE, "");
    }
    let idle = !job.busy();
    if mode.streams() {
        for n in 0..3 {
            let index = n as usize;
            ui.enable(INPUT + n, idle);
            for lang in 0..2 {
                let id = FIRST_LANG + 2 * n + lang;
                ui.check(id, job.languages[index] == lang as usize);
                ui.enable(id, idle && job.source[index].is_some());
            }
            ui.enable(REMOVE + n, idle && (n != 1 || job.source[index].is_some()));
            let lang = if job.languages[index] == 0 {
                "RU"
            } else {
                "EN"
            };
            let gain = if job.running {
                format!("{lang}  ·  {}%", job.gain[index])
            } else {
                format!("{}%", job.gain[index])
            };
            ui.title(GAIN + n, &gain);
            let mix = (idle || job.capturing()) && job.source[index].is_some();
            ui.enable(GAIN + n, mix);
            ui.title(
                MUTE + n,
                if job.muted[index] {
                    "Включить"
                } else {
                    "Заглушить"
                },
            );
            ui.enable(MUTE + n, mix);
            ui.check(MUTE + n, job.muted[index]);
        }
        ui.title(
            REMOVE,
            if job.source[0].is_some() {
                "Выкл."
            } else {
                "Вкл."
            },
        );
        let folder = job
            .folder
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("Папка записи");
        ui.title(FOLDER, folder);
        ui.title(
            START,
            if job.running {
                "Стоп"
            } else if mode == Mode::Record {
                "Записать"
            } else {
                "Начать"
            },
        );
        ui.enable(START, !job.stopping);
        ui.title(
            PAUSE,
            if job.state.paused {
                "Продолжить"
            } else {
                "Пауза"
            },
        );
        ui.enable(PAUSE, job.capturing());
        ui.enable(REFRESH, idle);
        ui.enable(
            ADD,
            idle && loopback::supported() && job.source[1] != Some(Source::Speakers),
        );
        ui.enable(FOLDER, idle);
        ui.check(FLOAT, job.floating);
    } else {
        let file = job.file_label();
        if job.media.tracks.len() > 1 {
            let mut items = vec!["Выбери дорожку для распознавания"];
            items.extend(job.media.tracks.iter().map(|s| s.label.as_str()));
            ui.choices(AUDIO_STREAM, &items);
            ui.select(AUDIO_STREAM, job.media.selected.map_or(0, |i| i + 1));
            ui.enable(AUDIO_STREAM, idle);
        }
        ui.title(
            LANGUAGE,
            if job.archive() {
                "Проект без повторного распознавания"
            } else if job.subtitles() {
                "Язык текста"
            } else {
                "Язык речи"
            },
        );
        ui.title(CHOOSE, file.unwrap_or("Выбрать файл"));
        ui.check(SOURCE_RU, job.languages[0] == 0);
        ui.check(SOURCE_EN, job.languages[0] == 1);
        ui.check(AUTO_LANGUAGE, job.automatic_language);
        ui.enable(AUTO_LANGUAGE, idle);
        ui.title(
            SWAP,
            if job.languages[0] == 0 {
                "С русского на английский"
            } else {
                "С английского на русский"
            },
        );
        ui.title(
            PROCESS,
            if job.running {
                "Отмена"
            } else if job.media.probing() {
                "Читаю файл…"
            } else if mode == Mode::Text || (job.subtitles() && job.translate) {
                "Перевести"
            } else if job.archive() || job.subtitles() {
                "Открыть"
            } else {
                "Распознать"
            },
        );
        ui.enable(
            PROCESS,
            !job.stopping && job.save.is_none() && (mode == Mode::Text || job.can_import()),
        );
        ui.enable(CLEAR_TYPED, idle && !ui.read_prefix(TYPED, 1).is_empty());
        for id in [CHOOSE, SOURCE_RU, SOURCE_EN, SWAP, TYPED] {
            ui.enable(id, idle);
        }
    }
    ui.enable(TRANSLATE, idle);
    ui.title(TRANSLATE, "Перевод");
    ui.check(TRANSLATE, job.translate);
    ui.title(
        EXPAND,
        if job.search.expanded {
            "Свернуть расшифровку"
        } else {
            "Развернуть и найти фразу"
        },
    );
    if ui.read(QUERY) != job.search.query {
        ui.title(QUERY, &job.search.query);
    }
    if job.paged() {
        let items = job.search.ranges(job.state.count);
        ui.choices(
            PAGE_RANGE,
            &items.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        ui.select(PAGE_RANGE, job.search.page);
    }
    if job.search.expanded {
        ui.title(
            MATCHES,
            &format!(
                "{} / {}",
                job.search.count(job.state.count),
                job.state.count
            ),
        );
        ui.enable(RESET_QUERY, !job.search.query.is_empty());
        ui.enable(LOCATE, job.search.count(job.state.count) > 0);
        ui.enable(EDIT, idle && job.search.count(job.state.count) > 0);
    }
    if job.reviewable() {
        ui.title(BACK_FIVE, "−5 с");
        ui.title(FORWARD_FIVE, "+5 с");
        for id in FIRST_WAVE..=LAST_WAVE {
            let track = job.tracks.get((id - FIRST_WAVE) as usize);
            let title = track.map_or("", |value| value.name.as_str());
            ui.title(
                id,
                if title == "Системный микрофон" {
                    "Микрофон"
                } else {
                    title
                },
            );
            ui.enable(id, job.wav.is_none());
        }
        if job.wav.is_none() {
            ui.title(SAVE_WAV, "В WAV");
        }
        ui.enable(SAVE_WAV, idle || job.wav.is_some());
        ui.enable(SOLO, job.wav.is_none());
        ui.title(
            PLAY,
            if job.player.is_some() {
                "Пауза"
            } else {
                "Слушать"
            },
        );
        ui.position(job.position, job.state.duration_ms);
        if job.tracks.len() > 1 {
            let mut names = vec!["Все дорожки"];
            names.extend(job.tracks.iter().map(|track| track.name.as_str()));
            ui.choices(SOLO, &names);
            ui.select(SOLO, job.solo.map_or(0, |i| i + 1));
        }
    }
    ui.title(
        MESSAGE,
        if job.playback_error.is_empty() {
            &job.notice.text
        } else {
            &job.playback_error
        },
    );
    ui.title(
        HEADER,
        if mode == Mode::Text {
            "Перевод"
        } else {
            "Расшифровка"
        },
    );
    ui.title(
        COPY_ORIGINAL,
        if job.copied == Some(false) {
            "Готово"
        } else {
            "Текст"
        },
    );
    ui.title(
        COPY_TRANSLATED,
        if job.copied == Some(true) {
            "Готово"
        } else if mode == Mode::Text {
            "Скопировать"
        } else {
            "Перевод"
        },
    );
    ui.title(
        EXPORT,
        if job.save.is_some() && job.wav.is_none() {
            "Сохраняю…"
        } else if job.state.folder.is_some() {
            "Открыть папку"
        } else {
            "Сохранить"
        },
    );
    ui.enable(EXPORT, idle);
    ui.title(
        EMPTY,
        if job.running {
            if mode.streams() {
                "Ожидаю речь…"
            } else {
                job.status()
            }
        } else if job.search.matches.is_some() {
            "Совпадений нет"
        } else if job.state.done {
            "Нет распознанных фраз"
        } else if mode == Mode::Text {
            "Здесь появится перевод"
        } else if mode == Mode::File {
            "Здесь появится текст"
        } else if job.translate {
            "Здесь появятся речь и перевод"
        } else {
            "Здесь появится текст"
        },
    );
}

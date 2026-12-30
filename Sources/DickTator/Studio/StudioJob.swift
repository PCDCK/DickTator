import AVFoundation
import AppKit
import Combine
import Core
import Foundation
import UniformTypeIdentifiers

struct StudioLane: Identifiable, Equatable {
  let id = UUID()
  let microphone: Bool
  var source: StudioSource?
  var language: Language

  func title(_ inputs: [Microphone]) -> String {
    switch source {
    case .microphone(let uid):
      if uid.isEmpty { return "Системный микрофон" }
      return inputs.first(where: { $0.uid == uid })?.name ?? "Микрофон недоступен"
    case .application(let app): return app.title
    case .system: return "Весь звук Mac"
    case nil: return microphone ? "Микрофон выключен" : "Выбрать приложение"
    }
  }
}

@MainActor final class StudioJob: ObservableObject {
  let page: StudioPage
  let preferences: UserDefaults
  @Published var lanes: [StudioLane]
  @Published var mics = [Microphone]()
  @Published var processes = [OutputProcess]()
  @Published var language: Language
  @Published var translate: Bool
  @Published var floating: Bool { didSet { stateChanged() } }
  @Published var output: URL
  @Published var file: URL?
  @Published var input = ""
  @Published var snapshot = StudioSnapshot()
  @Published var history = [StudioSnapshot.Cue]()
  @Published var levels = [Int]()
  @Published var tracks = [StudioTrack]()
  @Published var running = false
  @Published var stopping = false
  @Published var saving = false
  @Published var message = ""
  @Published var error = ""
  @Published var copied: Bool?

  var stateChanged: () -> Void = {}
  var canStart: () -> Bool = { true }
  var mayChooseApp: Bool { OutputProcess.supported && !lanes.contains { $0.source == .system } }
  var hasResult: Bool { snapshot.count > 0 }
  var hasTranslation: Bool { snapshot.recent.contains { !$0.translated.isEmpty } }
  var capturing: Bool { page.streams && running && !stopping }
  var activity: String {
    if stopping || snapshot.finishing { return "Завершаю…" }
    if running && snapshot.paused { return "Пауза" }
    if running && session == nil && snapshot.durationMs == 0 { return "Подключаю…" }
    if running && page.streams { return page == .record ? "Идёт запись" : "Слушаю" }
    if running { return page == .text ? "Перевожу…" : "Распознаю…" }
    if snapshot.done { return page == .record ? "Запись завершена" : "Готово" }
    return page == .record ? "Готов к записи" : "Готов к работе"
  }

  private var capture: StudioCapture?
  private var session: StudioSession?
  private var timer: Timer?
  private var consent: UUID?
  private var copyTimer: Timer?
  private var closing = false
  private var suppressResults = false
  private var resources: URL?

  init(_ page: StudioPage, preferences: UserDefaults = .standard, resources: URL? = Bundle.main.resourceURL) {
    self.page = page
    self.preferences = preferences
    self.resources = resources
    language = Language(rawValue: preferences.string(forKey: "studio.\(page.rawValue).language") ?? "") ?? .russian
    let microphone = Language(rawValue: preferences.string(forKey: "studio.mic") ?? "") ?? .russian
    let application = Language(rawValue: preferences.string(forKey: "studio.app") ?? "") ?? .english
    lanes = [
      StudioLane(microphone: true, source: .microphone(""), language: microphone),
      StudioLane(microphone: false, source: nil, language: application),
    ]
    translate = page == .text || (preferences.object(forKey: "studio.\(page.rawValue).translate") as? Bool ?? true)
    floating = page == .live
    if let stored = preferences.url(forKey: "studio.folder") {
      output = stored
    } else {
      output = URL.musicDirectory.appending(path: "DickTator", directoryHint: .isDirectory)
    }
  }

  func refresh() {
    guard !running && page.streams else { return }
    mics = Microphone.available()
    processes = OutputProcess.available()
  }

  func meter(_ lane: StudioLane) -> StudioSnapshot.Meter? {
    guard running, !snapshot.paused, let index = lanes.filter({ $0.source != nil })
      .firstIndex(where: { $0.id == lane.id }), snapshot.meters.indices.contains(index)
    else { return nil }
    return snapshot.meters[index]
  }

  func setSource(_ source: StudioSource?, index: Int) {
    guard !running, lanes.indices.contains(index) else { return }
    lanes[index].source = source
    if source == .system {
      lanes = [lanes[0], lanes[index]]
    }
    error = ""
  }

  func chooseAudio() {
    let panel = NSOpenPanel()
    panel.title = "Выбери аудиофайл"
    panel.canChooseDirectories = false
    panel.allowsMultipleSelection = false
    panel.allowedContentTypes = Self.extensions.compactMap { UTType(filenameExtension: $0) }
    panel.begin { [weak self] response in
      if response == .OK, let url = panel.url { self?.selectAudio(url) }
    }
  }
  static let extensions = ["wav", "wave", "flac", "mp3", "m4a", "mp4", "aac", "ogg", "oga", "aiff", "aif", "caf", "mka", "mkv"]
  func selectAudio(_ url: URL) {
    guard !running, !saving else { return }
    guard url.isFileURL, Self.extensions.contains(url.pathExtension.lowercased()) else {
      error = "Выбери поддерживаемый аудиофайл."
      return
    }
    if url != file { clear() }
    file = url
    error = ""
  }

  private func chooseFolder(_ prompt: String, completion: @escaping (URL) -> Void) {
    let panel = NSOpenPanel()
    panel.canCreateDirectories = true
    panel.canChooseDirectories = true
    panel.canChooseFiles = false
    panel.prompt = prompt
    panel.directoryURL = output
    panel.begin { response in
      if response == .OK, let url = panel.url { completion(url) }
    }
  }
  func setOutputFolder() {
    chooseFolder("Выбрать папку") { [weak self] url in
      guard let self, !self.running else { return }
      self.output = url
      self.preferences.set(url, forKey: "studio.folder")
    }
  }

  private func parameters() throws -> (StudioConfig, [StudioSource]) {
    var sources: [StudioSource] = []
    var tracks: [StudioTrack] = []
    if page.streams {
      let selected = lanes.filter { $0.source != nil }
      sources = selected.compactMap(\.source)
      try StudioSource.validate(sources)
      tracks = selected.map {
        StudioTrack(name: $0.title(mics), language: $0.language.rawValue)
      }
    } else {
      if page == .file && file == nil { throw StudioError("Сначала выбери аудиофайл.") }
      if page == .text && input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
        throw StudioError("Введи текст для перевода.")
      }
      tracks = [StudioTrack(name: page == .file ? "Файл" : "Текст", language: language.rawValue)]
    }
    let config = StudioConfig(
      mode: page.rawValue, tracks: tracks, translate: translate || page == .text,
      input: file?.path, output: page == .record ? output.path : nil,
      text: page == .text ? input : "")
    return (config, sources)
  }

  func start() {
    guard !running, !saving else { return }
    guard canStart() else {
      error = "Сначала останови активную запись или диктовку."
      return
    }
    error = ""
    do {
      let (config, sources) = try parameters()
      guard let resources else { throw StudioError("Не удалось найти ресурсы приложения.") }
      if sources.contains(where: \.mic) && !PermissionManager.microphone {
        guard AVCaptureDevice.authorizationStatus(for: .audio) == .notDetermined else {
          throw StudioError("Открой доступ к микрофону в системных настройках или отключи его в списке.")
        }
        let token = UUID()
        consent = token
        running = true
        stateChanged()
        AVCaptureDevice.requestAccess(for: .audio) { [weak self] granted in
          DispatchQueue.main.async {
            guard let self, self.consent == token else { return }
            self.consent = nil
            self.running = false
            self.stateChanged()
            if granted { self.start() }
            else { self.error = "Нет доступа к микрофону. Можно выбрать только звук приложения." }
          }
        }
        return
      }
      preferences.set(language.rawValue, forKey: "studio.\(page.rawValue).language")
      preferences.set(translate, forKey: "studio.\(page.rawValue).translate")
      if page.streams {
        preferences.set(lanes[0].language.rawValue, forKey: "studio.mic")
        preferences.set(lanes[1].language.rawValue, forKey: "studio.app")
      }
      clear()
      tracks = config.tracks
      running = true
      snapshot.loading = true
      let capture = StudioCapture()
      self.capture = capture
      stateChanged()
      capture.start(config: config, sources: sources, resources: resources) { [weak self] result in
        guard let self else { return }
        switch result {
        case .failure(let error):
          if !self.stopping { self.error = error.localizedDescription }
          self.finished()
        case .success(let session):
          self.session = session
          let timer = Timer(timeInterval: self.page.streams ? 0.1 : 0.15, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.poll() }
          }
          timer.tolerance = 0.02
          self.timer = timer
          RunLoop.main.add(timer, forMode: .common)
          self.poll()
        }
      }
    } catch {
      self.error = error.localizedDescription
    }
  }

  private func poll() {
    guard running, !closing, let session else { return }
    do {
      let state = try session.snapshot()
      if snapshot != state { snapshot = state }
      if page.streams && !state.paused && !state.done {
        levels.append(state.meters.map(\.level).max() ?? 0)
        if levels.count > 80 { levels.removeFirst() }
      }
      if state.finishing && !stopping { stop() }
      guard state.done else { return }
      if !suppressResults && state.count > 0 {
        history = try session.cues()
      }
      error = state.error == "Обработка отменена" ? "" : state.error
      if state.count == 0 && error.isEmpty && state.error.isEmpty {
        message = state.meters.contains(where: \.active) || page == .file
          ? "Речь не распознана. Проверь язык и уровень звука."
          : "Нет звука. Проверь источник и разрешения."
      } else if page.streams && state.meters.contains(where: { !$0.active }) && error.isEmpty {
        let quiet = zip(tracks, state.meters).filter { !$0.1.active }.map { $0.0.name }
        message = "Без звука · " + quiet.joined(separator: ", ")
      }
      finished()
    } catch {
      self.error = "Не удалось получить результат."
      session.stop()
      finished()
    }
  }

  func pause() {
    guard capturing, let session else { return }
    session.pause(!snapshot.paused)
    poll()
    stateChanged()
  }
  func stop() {
    guard running && !stopping else { return }
    if consent != nil {
      consent = nil
      running = false
      stateChanged()
      return
    }
    stopping = true
    capture?.stop()
    stateChanged()
  }
  private func finished() {
    guard !closing else { return }
    closing = true
    timer?.invalidate()
    timer = nil
    capture?.stop { [weak self] in
      guard let self else { return }
      self.capture = nil
      self.stopping = false
      self.running = false
      self.closing = false
      if self.suppressResults { self.clear() }
      self.stateChanged()
    }
  }
  func suspend() {
    if page == .text { input = "" }
    if running {
      suppressResults = true
      stop()
    }
    if !running { clear() }
  }

  func clear() {
    guard !running, !saving else { return }
    session = nil
    tracks = []
    history = []
    levels = []
    message = ""
    error = ""
    copied = nil
    suppressResults = false
    snapshot = StudioSnapshot()
  }

  func copy(translated: Bool, board: NSPasteboard = .general) {
    guard let content = session?.text(translated: translated), !content.isEmpty else { return }
    board.clearContents()
    guard board.setString(content, forType: .string) else {
      error = "Не удалось скопировать текст."
      return
    }
    copied = translated
    copyTimer?.invalidate()
    copyTimer = Timer.scheduledTimer(withTimeInterval: 1.7, repeats: false) { [weak self] _ in
      Task { @MainActor in self?.copied = nil }
    }
  }
  func swap() {
    guard !running else { return }
    if let result = session?.text(translated: true), !result.isEmpty {
      input = result.trimmingCharacters(in: .newlines)
    }
    language = language == .english ? .russian : .english
    clear()
  }
  func openResult() {
    if let path = snapshot.folder {
      if !NSWorkspace.shared.open(URL(fileURLWithPath: path, isDirectory: true)) {
        error = "Не удалось открыть папку."
      }
    }
  }
  func export() {
    guard let session, !running, !saving else { return }
    chooseFolder("Сохранить сюда") { [weak self] url in
      guard let self, self.session === session, !self.running, !self.saving else { return }
      self.saving = true
      self.stateChanged()
      DispatchQueue.global(qos: .userInitiated).async {
        let result = Result { try session.save(to: url); return try session.snapshot() }
        DispatchQueue.main.async {
          self.saving = false
          switch result {
          case .success(let snapshot): self.snapshot = snapshot
          case .failure(let error): self.error = error.localizedDescription
          }
          self.stateChanged()
        }
      }
    }
  }
}

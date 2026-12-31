import AppKit
import Core

protocol DictationAudio: AnyObject {
  func load(completion: @escaping (Bool) -> Void)
  func unload()
  func start(
    _ id: UUID, device: String, language: Language,
    event: @escaping (AudioCaptureService.Event) -> Void)
  func stop(_ id: UUID, cancel: Bool)
  func shutdown()
}

extension AudioCaptureService: DictationAudio {}

protocol DictationDisplay: AnyObject {
  func begin(_ code: String)
  func volume(_ value: Float)
  func draft(_ text: String?, language: Language?)
  func processing()
  func manual(
    _ text: String, uncertain: Bool, copy: @escaping () -> Void, dismiss: @escaping () -> Void)
  func noSpeech()
  func microphoneError()
  func modelError()
  func hide(immediate: Bool)
}

extension OverlayController: DictationDisplay {}

final class DictationController {
  private let settings: SettingsStore
  private var display: DictationDisplay?
  private var overlay: DictationDisplay {
    if let display { return display }
    let panel = OverlayController()
    display = panel
    return panel
  }
  private let audio: DictationAudio
  private let permissionsReady: () -> Bool
  private let captureTarget: () -> FocusedTarget?
  private let now: () -> TimeInterval
  private let insertion = TextInsertionService()
  private var target: FocusedTarget?
  private weak var localEditor: NSTextView?
  private var localSelection: NSRange?
  private var state = DictationState()
  private var timeout: Timer?
  private var loadToken: UUID?
  private(set) var loaded = false
  var update: (PulseStatus) -> Void = { _ in }
  init(
    _ settings: SettingsStore, audio: DictationAudio = AudioCaptureService(),
    overlay: DictationDisplay? = nil,
    permissionsReady: @escaping () -> Bool = { PermissionManager.ready },
    captureTarget: @escaping () -> FocusedTarget? = FocusedTarget.capture,
    now: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
  ) {
    self.settings = settings
    self.audio = audio
    self.display = overlay
    self.permissionsReady = permissionsReady
    self.captureTarget = captureTarget
    self.now = now
  }
  // Only build the panel when the shortcut is about to be enabled, so the
  // first key press doesn't have to allocate a window or initialize SwiftUI.
  func prepareDisplay() { _ = overlay }
  func load(_ completion: @escaping (Bool) -> Void) {
    let token = UUID()
    loadToken = token
    audio.load { [weak self] success in
      guard let self, self.loadToken == token else { return }
      self.loadToken = nil
      self.loaded = success
      if success {
        self.reset()
      } else {
        self.state.fail()
        self.update(.modelError)
      }
      completion(success)
    }
  }

  func unload() {
    guard loaded || loadToken != nil else { return }
    loadToken = nil
    cancel()
    loaded = false
    audio.unload()
  }

  /// A refused start must not arm cancellation for another session.
  @discardableResult
  func handle(_ action: KeyGesture.Action) -> Bool {
    switch action {
    case .start:
      guard loaded, !state.busy, permissionsReady(), let token = state.begin(at: now()) else {
        return false
      }
      timeout?.invalidate()
      audio.start(token, device: settings.device, language: settings.language) {
        [weak self] event in
        self?.receive(event, token)
      }
      overlay.begin(settings.language.shortName)
      update(.listening)
      clearTarget()
      // Manual mode never inspects the foreground field or changes its content.
      guard settings.automaticInsertion else { return true }
      if NSApp?.isActive == true, let editor = NSApp.keyWindow?.firstResponder as? NSTextView,
        editor.isEditable, !(editor.delegate is NSSecureTextField)
      {
        localEditor = editor
        localSelection = editor.selectedRange()
      } else {
        target = captureTarget()
      }
    case .finish:
      guard state.recording else { return false }
      let token = state.id
      state.release(at: now())
      if state.phase == .cancelled {
        audio.stop(token, cancel: true)
        reset()
        return true
      }
      audio.stop(token, cancel: false)
      overlay.processing()
      update(.processing)
    case .cancel:
      guard state.recording else { return false }
      cancel()
    case .none: return false
    }
    return true
  }

  private func receive(_ event: AudioCaptureService.Event, _ token: UUID) {
    guard token == state.id else { return }
    switch event {
    case .started: state.started(token)
    case .draft(let preview, let language):
      if state.recording { overlay.draft(preview, language: language) }
    case .volume(let value): if state.recording { overlay.volume(value) }
    case .failed, .modelError:
      guard state.recording || state.phase == .processing else { return }
      audio.stop(token, cancel: true)
      clearTarget()
      state.fail()
      if case .modelError = event {
        update(.modelError)
        overlay.modelError()
      } else {
        update(.microphoneError)
        overlay.microphoneError()
      }
      expire(in: 3)
    case .final(let value):
      let text = InsertionPolicy.safeText(value)
      guard state.phase == .processing else { return }
      guard permissionsReady() else {
        cancel()
        return
      }
      guard state.claim(token, hasText: !text.isEmpty) else {
        clearTarget()
        update(.noSpeech)
        overlay.noSpeech()
        expire(in: 3)
        return
      }
      if !settings.automaticInsertion { clearTarget() }
      if let editor = localEditor, NSApp.isActive, NSApp.keyWindow?.firstResponder === editor,
        editor.selectedRange() == localSelection, editor.isEditable
      {
        editor.insertText(text, replacementRange: editor.selectedRange())
        state.complete(token, manual: false)
        reset()
        return
      }
      insertion.insert(text, target: target) { [weak self] result in
        guard let self, self.state.id == token else { return }
        self.clearTarget()
        self.state.complete(token, manual: result != .inserted)
        if result == .inserted {
          self.reset()
          return
        }
        self.update(result == .verify ? .verify : .manual)
        self.overlay.manual(
          text, uncertain: result == .verify,
          copy: { [weak self] in
            guard let self, self.state.id == token, self.state.phase == .manual else { return }
            if TextInsertionService.copy(text) { self.reset() }
          },
          dismiss: { [weak self] in
            guard let self, self.state.id == token, self.state.phase == .manual else { return }
            self.reset()
          })
        self.expire(in: 30)
      }
    }
  }
  private func expire(in seconds: TimeInterval) {
    timeout?.invalidate()
    let token = state.id
    timeout = Timer.scheduledTimer(withTimeInterval: seconds, repeats: false) { [weak self] _ in
      guard let self, self.state.id == token else { return }
      self.reset()
    }
  }
  func invalidateTarget() {
    localEditor = nil
    target?.invalidate()
  }
  private func clearTarget() {
    target = nil
    localEditor = nil
    localSelection = nil
  }
  func cancel() {
    guard loaded else { return }
    audio.stop(state.id, cancel: true)
    insertion.restore()
    state.cancel()
    reset(immediate: true)
  }
  private func reset(immediate: Bool = false) {
    timeout?.invalidate()
    clearTarget()
    state.ready()
    display?.hide(immediate: immediate)
    update(.ready)
  }
  func shutdown() {
    loadToken = nil
    cancel()
    loaded = false
    audio.shutdown()
  }
}

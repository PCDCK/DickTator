import AppKit
import Core
import SwiftUI

private final class StudioWindow: NSWindow {
  override func miniaturize(_ sender: Any?) { performClose(sender) }
}

// Display wake can precede login. Keep capture and private content disabled
// until every independently reported reason for suspending has cleared.
enum StudioInterruption: Hashable {
  case system, display, session, lock
  static let locked = Notification.Name("com.apple.screenIsLocked")
  static let unlocked = Notification.Name("com.apple.screenIsUnlocked")
  init?(_ name: Notification.Name) {
    switch name {
    case NSWorkspace.willSleepNotification, NSWorkspace.didWakeNotification: self = .system
    case NSWorkspace.screensDidSleepNotification, NSWorkspace.screensDidWakeNotification: self = .display
    case NSWorkspace.sessionDidResignActiveNotification, NSWorkspace.sessionDidBecomeActiveNotification: self = .session
    case Self.locked, Self.unlocked: self = .lock
    default: return nil
    }
  }
}

@MainActor final class StudioWorkspace: NSObject, ObservableObject, NSWindowDelegate {
  @Published var page: StudioPage = .record
  let settings: SettingsStore
  let status: WelcomeStatus
  let jobs: [StudioPage: StudioJob]
  var changed: () -> Void = {}
  private var window: NSWindow?
  private var compact: NSWindow?
  private var captions: NSPanel?
  private var terminating = false
  private var interruptions = Set<StudioInterruption>()
  var suspended: Bool { !interruptions.isEmpty }
  private var quitting = false

  var showingDictation: Bool {
    compact?.isVisible == true || (window?.isVisible == true && page == .dictation)
  }
  var recording: StudioJob? {
    if let job = jobs[.record], job.running { return job }
    if let job = jobs[.live], job.running { return job }
    return nil
  }
  var current: StudioJob? {
    recording ?? jobs[.file].flatMap { $0.running ? $0 : nil }
      ?? jobs[.text].flatMap { $0.running ? $0 : nil }
  }
  var working: Bool { jobs.values.contains { $0.running || $0.saving } }

  init(settings: SettingsStore, status: WelcomeStatus, preferences: UserDefaults = .standard) {
    self.settings = settings
    self.status = status
    jobs = Dictionary(uniqueKeysWithValues: StudioPage.allCases.filter { $0 != .dictation }
      .map { ($0, StudioJob($0, preferences: preferences)) })
    super.init()
    status.openStudio = { [weak self] in self?.showStudio() }
    for job in jobs.values {
      job.stateChanged = { [weak self] in self?.sync() }
      job.mayPlay = { [weak self] in
        guard let self else { return false }
        return !self.terminating && !self.suspended && !self.status.phase.busy && self.recording == nil
      }
      job.canStart = { [weak self, page = job.page] in
        guard let self, !self.terminating, !self.suspended else { return false }
        return !page.streams || (!self.status.phase.busy && self.recording == nil)
      }
    }
  }

  func select(_ page: StudioPage) {
    if self.page != page { stopPlayback() }
    self.page = page
    if page == .dictation {
      status.refresh()
      status.inputs = Microphone.available()
    } else { jobs[page]?.refresh() }
  }

  func openFiles(_ urls: [URL]) {
    guard !suspended, !terminating, let job = jobs[.file] else { return }
    show(.file)
    guard !job.running, !job.saving, job.editing == nil else {
      job.error = "Заверши работу с текущим файлом и повтори открытие."
      return
    }
    guard urls.count == 1, let url = urls.first else {
      job.error = "Открой один файл за раз."
      return
    }
    job.selectAudio(url)
    if job.file == url && job.isProject { job.start() }
  }

  func showDictation() {
    guard !suspended, !terminating else { return }
    if window?.isVisible == true { hide() }
    status.refresh()
    status.inputs = Microphone.available()
    if compact == nil {
      let host = NSHostingController(rootView: WelcomeView(status: status, settings: settings))
      host.sizingOptions = [.preferredContentSize, .intrinsicContentSize]
      let w = StudioWindow(contentViewController: host)
      w.styleMask = [.titled, .closable, .miniaturizable]
      w.title = "DickTator"
      w.titleVisibility = .hidden
      w.titlebarAppearsTransparent = true
      w.backgroundColor = PulsePalette.window
      w.isReleasedWhenClosed = false
      w.isRestorable = false
      w.delegate = self
      w.center()
      compact = w
    }
    NSApp.activate(ignoringOtherApps: true)
    compact?.makeKeyAndOrderFront(nil)
  }

  func reopen() {
    if window?.isVisible == true { show() }
    else { showDictation() }
  }

  func showStudio() {
    show(current?.page ?? (page == .dictation ? .record : page))
  }

  func show(_ requested: StudioPage? = nil) {
    guard !suspended, !terminating else { return }
    if compact?.isVisible == true { hide() }
    select(requested ?? page)
    if window == nil {
      let host = NSHostingController(rootView: StudioView(studio: self))
      host.sizingOptions = []
      let w = StudioWindow(contentViewController: host)
      w.styleMask = [.titled, .closable, .miniaturizable, .resizable]
      w.title = "DickTator"
      w.titleVisibility = .hidden
      w.titlebarAppearsTransparent = true
      w.backgroundColor = PulsePalette.window
      w.isReleasedWhenClosed = false
      w.isRestorable = false
      w.delegate = self
      let available = NSScreen.main?.visibleFrame.size ?? StudioView.ideal
      w.contentMinSize = StudioView.minimum
      w.setContentSize(.init(width: min(StudioView.ideal.width, available.width),
                             height: min(StudioView.ideal.height, available.height - 32)))
      w.center()
      w.setFrameAutosaveName("DickTator Studio")
      window = w
    }
    NSApp.activate(ignoringOtherApps: true)
    window?.makeKeyAndOrderFront(nil)
  }

  func hide() {
    stopPlayback()
    compact?.orderOut(nil)
    window?.orderOut(nil)
    status.testID = UUID()
  }
  func stopPlayback() { for job in jobs.values { job.pausePlayback() } }
  func windowShouldClose(_ sender: NSWindow) -> Bool {
    hide()
    return false
  }
  private func sync() {
    let hold = working || jobs.values.contains { $0.editing != nil || $0.hasSuspendedEdits }
    if status.studioWorking != hold { status.studioWorking = hold }
    objectWillChange.send()
    changed()
    if let job = recording, job.floating && job.capturing && !suspended {
      if captions == nil {
        let panel = NSPanel(
          contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
          backing: .buffered, defer: false)
        panel.isFloatingPanel = true
        panel.becomesKeyOnlyIfNeeded = true
        panel.isMovableByWindowBackground = true
        panel.level = .floating
        panel.isOpaque = false
        panel.hasShadow = true
        panel.backgroundColor = .clear
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .transient]
        panel.animationBehavior = .none
        panel.isReleasedWhenClosed = false
        let view = NSHostingView(rootView: StudioCaptions(job: job))
        view.sizingOptions = []
        panel.contentView = view
        let screen = NSScreen.main?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1024, height: 768)
        let width = min(770, screen.width - 48)
        panel.setFrame(.init(x: screen.midX - width / 2, y: screen.minY + 44, width: width,
                             height: 146), display: true)
        panel.orderFrontRegardless()
        captions = panel
      }
    } else {
      captions?.orderOut(nil)
      captions = nil
    }
    if terminating && !working && !quitting {
      // A failed save leaves its editor open. Keep that draft available
      // even when Quit was requested while the writer was running.
      if let failed = jobs.values.first(where: { !$0.corrections.isEmpty || $0.hasSuspendedEdits }) {
        terminating = false
        DispatchQueue.main.async { [weak self] in
          NSApp.reply(toApplicationShouldTerminate: false)
          self?.show(failed.page)
        }
        return
      }
      quitting = true
      DispatchQueue.main.async { NSApp.reply(toApplicationShouldTerminate: true) }
    }
  }

  func suspend(_ reason: StudioInterruption) {
    guard interruptions.insert(reason).inserted, interruptions.count == 1 else { return }
    hide()
    for job in jobs.values { job.suspend() }
    sync()
  }
  func resume(_ reason: StudioInterruption) {
    guard interruptions.remove(reason) != nil, !suspended else { return }
    for job in jobs.values { job.resume() }
    sync()
  }
  func quit() -> NSApplication.TerminateReply {
    stopPlayback()
    if jobs.values.contains(where: { $0.hasSuspendedEdits && !$0.saving }) { return .terminateCancel }
    let edits = jobs.values.filter { !$0.saving && !$0.corrections.isEmpty }
    if let job = edits.first {
      show(job.page)
      let alert = NSAlert()
      alert.messageText = "Выйти без сохранения правок?"
      alert.informativeText = "Несохранённые изменения расшифровок будут потеряны."
      alert.addButton(withTitle: "Продолжить правку")
      alert.addButton(withTitle: "Выйти без сохранения")
      guard alert.runModal() == .alertSecondButtonReturn else { return .terminateCancel }
    }
    jobs.values.filter { !$0.saving }.forEach { $0.endEditing() }
    guard working else { return .terminateNow }
    terminating = true
    for job in jobs.values { job.stop() }
    sync()
    return .terminateLater
  }
}

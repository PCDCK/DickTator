import AppKit
import Core

@MainActor final class AppController: NSObject, NSApplicationDelegate {
  private let settings = SettingsStore()
  private let status = WelcomeStatus()
  private lazy var studio = StudioWorkspace(settings: settings, status: status)
  private lazy var menu = MenuBarController(settings, status: status)
  private lazy var updates = UpdateController(status: status)
  private lazy var dictation = DictationController(settings)
  private lazy var keys = HotkeyManager(settings)
  private var permissionCheck: Timer?
  private var monitoring = false
  private var suspended: Bool { studio.suspended }
  private var ready = false
  private var pendingFiles: [URL] = []

  func application(_ application: NSApplication, open urls: [URL]) {
    guard !suspended else { return }
    if ready { studio.openFiles(urls) }
    else { pendingFiles.append(contentsOf: urls) }
  }

  func applicationDidFinishLaunching(_ notification: Notification) {
    NSApp.setActivationPolicy(.accessory)
    configureEditing()
    menu.showSetup = { [weak self] in self?.studio.showDictation() }
    menu.showStudio = { [weak self] in self?.studio.showStudio() }
    menu.pauseStudio = { [weak self] in self?.studio.recording?.pause() }
    menu.stopStudio = { [weak self] in self?.studio.current?.stop() }
    menu.checkUpdates = { [weak self] in self?.updates.show() }
    studio.changed = { [weak self] in
      guard let self else { return }
      let active = self.studio.current
      self.menu.activity = active.map { "\($0.page.title) · \($0.activity)" }
      self.menu.recording = self.studio.recording != nil
      self.menu.canPause = self.studio.recording?.capturing == true
      self.menu.paused = self.studio.recording?.snapshot.paused == true
      self.menu.refreshStatus()
    }
    settings.shortcutChanged = { [weak self] in
      guard let self else { return }
      if self.monitoring { self.keys.install() }
    }
    status.finish = { [weak self] in
      guard PermissionManager.ready else { return }
      self?.settings.configured = true
      self?.studio.hide()
    }
    dictation.update = { [weak self] phase in
      self?.status.phase = phase
      self?.menu.refreshStatus()
    }
    keys.onAction = { [weak self] action in
      guard let self, !self.suspended, self.studio.recording == nil else { return false }
      self.studio.stopPlayback()
      return self.dictation.handle(action)
    }
    dictation.load { [weak self] _ in self?.checkPermissions() }
    let reason = NSAppleEventManager.shared().currentAppleEvent?
      .paramDescriptor(forKeyword: AEKeyword(keyAEPropData))?.enumCodeValue
    ready = true
    if !pendingFiles.isEmpty {
      studio.openFiles(pendingFiles)
      pendingFiles.removeAll()
    } else if reason != OSType(keyAELaunchedAsLogInItem) { studio.showDictation() }
    let workspace = NSWorkspace.shared.notificationCenter
    for event in [
      NSWorkspace.willSleepNotification, NSWorkspace.screensDidSleepNotification,
      NSWorkspace.sessionDidResignActiveNotification,
    ] {
      workspace.addObserver(self, selector: #selector(suspend), name: event, object: nil)
    }
    for event in [
      NSWorkspace.didWakeNotification, NSWorkspace.sessionDidBecomeActiveNotification,
      NSWorkspace.screensDidWakeNotification,
    ] {
      workspace.addObserver(self, selector: #selector(resume), name: event, object: nil)
    }
    workspace.addObserver(
      self, selector: #selector(focusChanged),
      name: NSWorkspace.didActivateApplicationNotification, object: nil)
    DistributedNotificationCenter.default().addObserver(
      self, selector: #selector(suspend),
      name: StudioInterruption.locked, object: nil)
    DistributedNotificationCenter.default().addObserver(
      self, selector: #selector(resume),
      name: StudioInterruption.unlocked, object: nil)
    scheduleChecks()
  }

  // An accessory app doesn't get the standard Edit menu from a storyboard.
  private func configureEditing() {
    let main = NSMenu()
    let edit = NSMenu(title: "Правка")
    for (title, selector, key) in [
      ("Отменить", Selector(("undo:")), "z"), ("Вернуть", Selector(("redo:")), "Z"),
      ("Вырезать", #selector(NSText.cut(_:)), "x"), ("Копировать", #selector(NSText.copy(_:)), "c"),
      ("Вставить", #selector(NSText.paste(_:)), "v"),
      ("Выбрать всё", #selector(NSText.selectAll(_:)), "a"),
    ] {
      edit.addItem(withTitle: title, action: selector, keyEquivalent: key)
    }
    let application = NSMenu()
    application.addItem(withTitle: "Скрыть окно", action: #selector(NSWindow.performClose(_:)),
                        keyEquivalent: "w")
    application.addItem(withTitle: "Завершить DickTator", action: #selector(NSApp.terminate(_:)),
                        keyEquivalent: "q")
    main.addItem(withTitle: "DickTator", action: nil, keyEquivalent: "").submenu = application
    main.addItem(withTitle: "Правка", action: nil, keyEquivalent: "").submenu = edit
    NSApp.mainMenu = main
  }

  private func scheduleChecks() {
    permissionCheck?.invalidate()
    let timer = Timer(timeInterval: monitoring || !studio.showingDictation ? 5 : 1, repeats: true) {
      [weak self] _ in Task { @MainActor in self?.checkPermissions() }
    }
    timer.tolerance = 0.25
    RunLoop.main.add(timer, forMode: .common)
    permissionCheck = timer
  }
  private func checkPermissions() {
    status.refresh()
    if studio.showingDictation {
      let inputs = Microphone.available()
      if status.inputs != inputs { status.inputs = inputs }
    }
    menu.refreshStatus()
    let shouldMonitor = !suspended && PermissionManager.ready && dictation.loaded
    guard shouldMonitor != monitoring else { return }
    monitoring = shouldMonitor
    if monitoring { keys.install() }
    else {
      keys.uninstall()
      dictation.cancel()
    }
    scheduleChecks()
  }
  @objc private func focusChanged(_ note: Notification) { dictation.invalidateTarget() }
  @objc private func suspend(_ note: Notification) {
    guard let reason = StudioInterruption(note.name) else { return }
    studio.suspend(reason)
    checkPermissions()
    dictation.cancel()
  }
  @objc private func resume(_ note: Notification) {
    guard let reason = StudioInterruption(note.name) else { return }
    studio.resume(reason)
    checkPermissions()
  }
  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
    studio.reopen()
    return true
  }
  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    studio.quit()
  }
  func applicationWillTerminate(_ notification: Notification) {
    permissionCheck?.invalidate()
    keys.uninstall()
    dictation.shutdown()
  }
}

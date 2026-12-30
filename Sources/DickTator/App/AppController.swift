import AppKit
import Core

final class AppController: NSObject, NSApplicationDelegate {
  private let settings = SettingsStore()
  private lazy var menu = MenuBarController(settings, status: welcome.status)
  @MainActor private lazy var updates = UpdateController(status: welcome.status)
  private lazy var dictation = DictationController(settings)
  private lazy var keys = HotkeyManager(settings)
  private let welcome = WelcomeController()
  private var permissionCheck: Timer?
  private var monitoring = false

  func applicationDidFinishLaunching(_ notification: Notification) {
    NSApp.setActivationPolicy(.accessory)
    menu.showSetup = { [weak self] in self?.showWelcome() }
    menu.checkUpdates = { [weak self] in self?.updates.show() }
    menu.changed = { [weak self] in
      guard let self else { return }
      self.welcome.status.key = self.settings.shortcut.title.lowercased()
      if self.monitoring { self.keys.install() }
    }
    welcome.status.finish = { [weak self] in
      guard PermissionManager.ready else { return }
      self?.settings.configured = true
      self?.welcome.close()
    }
    dictation.update = { [weak self] phase in
      self?.welcome.status.phase = phase
      self?.menu.refreshStatus()
    }
    keys.onAction = { [weak self] action in self?.dictation.handle(action) ?? false }
    dictation.load { [weak self] success in
      guard let self else { return }
      if !success { self.showWelcome() }
      self.checkPermissions()
    }
    if !settings.configured || !PermissionManager.ready { showWelcome() }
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
      name: Notification.Name("com.apple.screenIsLocked"), object: nil)
    DistributedNotificationCenter.default().addObserver(
      self, selector: #selector(resume),
      name: Notification.Name("com.apple.screenIsUnlocked"), object: nil)
    scheduleChecks()
  }
  private func showWelcome() { welcome.show(settings.shortcut.title.lowercased()) }
  private func scheduleChecks() {
    permissionCheck?.invalidate()
    let timer = Timer(timeInterval: monitoring ? 5 : 1, repeats: true) { [weak self] _ in
      self?.checkPermissions()
    }
    timer.tolerance = 0.25
    RunLoop.main.add(timer, forMode: .common)
    permissionCheck = timer
  }
  private var suspended = false
  private func checkPermissions() {
    welcome.status.refresh()
    menu.refreshStatus()
    let shouldMonitor = !suspended && PermissionManager.ready && dictation.loaded
    guard shouldMonitor != monitoring else { return }
    monitoring = shouldMonitor
    if monitoring {
      keys.install()
    } else {
      keys.uninstall()
      dictation.cancel()
      if !suspended { showWelcome() }
    }
    scheduleChecks()
  }
  @objc private func focusChanged(_ note: Notification) { dictation.invalidateTarget() }
  @objc private func suspend(_ note: Notification) {
    suspended = true
    checkPermissions()
    dictation.cancel()
  }
  @objc private func resume(_ note: Notification) {
    suspended = false
    checkPermissions()
  }
  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool
  {
    showWelcome()
    return true
  }
  func applicationWillTerminate(_ notification: Notification) {
    permissionCheck?.invalidate()
    keys.uninstall()
    dictation.shutdown()
  }
}

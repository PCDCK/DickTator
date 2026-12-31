import AppKit
import Core
import ServiceManagement
import SwiftUI

struct PulseMenuHeader: View {
  @ObservedObject var status: WelcomeStatus
  var activity: String?
  @Environment(\.colorScheme) private var scheme

  var body: some View {
    let palette = PulsePalette(scheme)
    HStack(spacing: 9) {
      Image(nsImage: PulseArt.icon)
        .resizable().interpolation(.high).frame(width: 42, height: 42)
        .accessibilityHidden(true)
      VStack(alignment: .leading, spacing: 3) {
        Text("DickTator").font(.system(size: 14, weight: .semibold))
        HStack(spacing: 6) {
          Circle().fill(activity != nil ? palette.accent : status.display.color(palette)).frame(width: 7, height: 7)
          Text(activity ?? status.display.title).font(.system(size: 12))
        }
      }
      Spacer(minLength: 0)
    }
    .padding(.horizontal, 12).padding(.vertical, 6)
    .accessibilityElement(children: .combine)
  }
}

final class MenuBarController: NSObject, NSMenuDelegate {
  private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
  private let settings: SettingsStore
  private let status: WelcomeStatus
  private struct Indicator: Equatable {
    let title: String
    let listening, recording, paused: Bool
  }
  private var lastStatus: Indicator?
  var statusImage: NSImage? { item.button?.image }
  var activity: String?
  var recording = false
  var canPause = false
  var paused = false
  var showStudio: () -> Void = {}
  var pauseStudio: () -> Void = {}
  var stopStudio: () -> Void = {}
  var showSetup: () -> Void = {}
  var checkUpdates: () -> Void = {}

  init(_ settings: SettingsStore, status: WelcomeStatus) {
    self.settings = settings
    self.status = status
    super.init()
    item.button?.image = PulseArt.menu
    item.button?.setAccessibilityLabel("DickTator")
    refreshStatus()
    let menu = NSMenu()
    menu.delegate = self
    menu.autoenablesItems = false
    item.menu = menu
  }

  private var activityTitle: String? {
    guard status.phase == .listening else { return activity }
    return [PulseStatus.listening.title, activity].compactMap { $0 }.joined(separator: " · ")
  }

  func refreshStatus() {
    let value = activityTitle ?? status.display.title
    let next = Indicator(title: value, listening: status.phase == .listening,
                         recording: recording, paused: paused)
    guard lastStatus != next else { return }
    lastStatus = next
    item.button?.toolTip = "DickTator · " + value
    item.button?.setAccessibilityValue(value)
    if recording || next.listening {
      let onHold = recording && paused && !next.listening
      let symbol = onHold ? "pause.circle.fill" : "record.circle.fill"
      let image = NSImage(systemSymbolName: symbol, accessibilityDescription: value)?
        .withSymbolConfiguration(.init(paletteColors: [onHold ? .systemOrange : .systemRed]))
      image?.isTemplate = false
      item.button?.image = image ?? PulseArt.menu
    } else { item.button?.image = PulseArt.menu }
  }

  private func action(
    _ menu: NSMenu, _ name: String, _ selector: Selector, value: String? = nil,
    checked: Bool = false, symbol: String? = nil
  ) {
    let entry = menu.addItem(withTitle: name, action: selector, keyEquivalent: "")
    entry.target = self
    entry.representedObject = value
    entry.state = checked ? .on : .off
    if let symbol { entry.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil) }
  }
  private func choices(
    _ menu: NSMenu, _ name: String, _ symbol: String, _ current: String,
    _ options: [(String, String)], _ selection: String, _ selector: Selector
  ) {
    let root = menu.addItem(withTitle: name, action: nil, keyEquivalent: "")
    root.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)
    if #available(macOS 14.4, *) {
      root.subtitle = current
    } else {
      root.title = name + " · " + current
    }
    let nested = NSMenu()
    nested.autoenablesItems = false
    for (code, title) in options {
      action(nested, title, selector, value: code, checked: code == selection)
    }
    root.submenu = nested
    root.isEnabled = !status.phase.busy
  }
  func menuNeedsUpdate(_ menu: NSMenu) {
    status.refresh()
    refreshStatus()
    menu.removeAllItems()
    let heading = NSMenuItem()
    let header = NSHostingView(rootView: PulseMenuHeader(status: status, activity: activityTitle))
    header.frame.size = NSSize(width: 270, height: 54)
    heading.view = header
    heading.isEnabled = false
    menu.addItem(heading)
    action(menu, "Открыть студию", #selector(studio), symbol: "macwindow")
    if activity != nil {
      if recording && canPause {
        action(menu, paused ? "Продолжить" : "Пауза", #selector(pause),
               symbol: paused ? "play.fill" : "pause.fill")
      }
      action(menu, recording ? "Остановить запись" : "Отменить обработку", #selector(stop),
             symbol: "stop.fill")
    }
    if !status.permissions {
      action(menu, "Настроить разрешения…", #selector(setup), symbol: "hand.raised")
    }
    menu.addItem(.separator())
    choices(
      menu, "Язык", "globe", settings.language.name,
      Language.allCases.map { ($0.rawValue, $0.name) }, settings.language.rawValue,
      #selector(language))
    choices(
      menu, "Клавиша", "keyboard", settings.shortcut.title,
      Shortcut.allCases.map { ($0.rawValue, $0.title) }, settings.shortcut.rawValue,
      #selector(key))
    let inputs = [("", "Системный")] + Microphone.available().map { ($0.uid, $0.name) }
    let mic = inputs.first { $0.0 == settings.device }?.1 ?? "Недоступен"
    choices(menu, "Микрофон", "mic", mic, inputs, settings.device, #selector(microphone))
    action(
      menu, "Вставлять автоматически", #selector(insertion),
      checked: settings.automaticInsertion, symbol: "text.cursor")
    menu.items.last?.isEnabled = !status.phase.busy
    let state = SMAppService.mainApp.status
    action(
      menu, state == .requiresApproval ? "Разрешить запуск при входе…" : "Запускать при входе",
      #selector(login), checked: state == .enabled, symbol: "power")
    menu.addItem(.separator())
    action(menu, "Проверить диктовку…", #selector(setup), symbol: "waveform")
    action(menu, "Проверить обновления…", #selector(checkRelease), symbol: "arrow.down.circle")
    menu.items.last?.isEnabled = !status.phase.busy
    action(menu, "О приложении", #selector(about), symbol: "info.circle")
    action(menu, "Завершить DickTator", #selector(quit), symbol: "xmark.circle")
    menu.items.last?.keyEquivalent = "q"
  }
  @objc private func studio() { showStudio() }
  @objc private func pause() { pauseStudio() }
  @objc private func stop() { stopStudio() }
  @objc private func setup() { showSetup() }
  @objc private func checkRelease() { checkUpdates() }
  @objc private func language(_ item: NSMenuItem) {
    if let value = item.representedObject as? String, let option = Language(rawValue: value) {
      settings.language = option
    }
  }
  @objc private func key(_ item: NSMenuItem) {
    if let value = item.representedObject as? String, let option = Shortcut(rawValue: value) {
      settings.shortcut = option
    }
  }
  @objc private func microphone(_ item: NSMenuItem) {
    if let value = item.representedObject as? String { settings.device = value }
  }
  @objc private func insertion() {
    if !status.phase.busy { settings.automaticInsertion.toggle() }
  }
  @objc private func login() {
    let service = SMAppService.mainApp
    do {
      if service.status == .enabled {
        try service.unregister()
      } else if service.status == .requiresApproval {
        SMAppService.openSystemSettingsLoginItems()
      } else {
        try service.register()
      }
    } catch {
      let alert = NSAlert()
      alert.messageText = "Не удалось изменить запуск при входе"
      alert.informativeText =
        "Перемести DickTator в «Программы» и проверь объекты входа в системных настройках."
      alert.addButton(withTitle: "Открыть настройки")
      alert.addButton(withTitle: "Закрыть")
      if alert.runModal() == .alertFirstButtonReturn { SMAppService.openSystemSettingsLoginItems() }
    }
  }
  @objc private func about() {
    NSApp.activate(ignoringOtherApps: true)
    NSApp.orderFrontStandardAboutPanel(options: [
      .applicationIcon: PulseArt.icon,
      .credits: NSAttributedString(
        string:
          "Локальная запись, диктовка и перевод\nTinyASR · Silero VAD · Firefox Translations"
      ),
    ])
  }
  @objc private func quit() { NSApp.terminate(nil) }
}

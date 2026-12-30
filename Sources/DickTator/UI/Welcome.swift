import AppKit
import Core
import SwiftUI

final class WelcomeStatus: ObservableObject {
  @Published var mic = PermissionManager.microphone
  @Published var ax = PermissionManager.accessibility
  @Published var inputs: [Microphone] = []
  @Published var testID = UUID()
  @Published var phase: PulseStatus = .loading
  var finish: () -> Void = {}

  var permissions: Bool { mic && ax }
  var canFinish: Bool { permissions && phase != .loading && phase != .modelError && !phase.busy }
  var display: PulseStatus {
    if phase == .modelError || phase == .loading { return phase }
    return permissions ? phase : .permissions
  }
  func refresh() {
    let currentMic = PermissionManager.microphone
    let currentAX = PermissionManager.accessibility
    if mic != currentMic { mic = currentMic }
    if ax != currentAX { ax = currentAX }
  }
}

struct WelcomeView: View {
  static let width: CGFloat = 500
  @ObservedObject var status: WelcomeStatus
  @ObservedObject var settings: SettingsStore
  @State private var test = ""
  @FocusState private var focused: Bool
  @Environment(\.controlActiveState) private var activity
  @Environment(\.colorScheme) private var scheme
  @Environment(\.colorSchemeContrast) private var contrast
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  private var palette: PulsePalette { PulsePalette(scheme) }
  private var disconnected: Bool {
    !settings.device.isEmpty && !status.inputs.contains { $0.uid == settings.device }
  }

  var body: some View {
    VStack(alignment: .leading, spacing: 19) {
      heading
      if !status.permissions {
        VStack(spacing: 12) {
          access(
            "Микрофон", "Запись при удержании клавиши", "mic.fill",
            status.mic, "Разрешить", PermissionManager.requestMic)
          Divider().padding(.leading, 33)
          access(
            "Универсальный доступ", "Горячая клавиша и вставка текста", "keyboard",
            status.ax, "Настроить", PermissionManager.requestAccessibility)
        }
      }
      preferences
      editor
      if status.phase == .modelError {
        Label(
          "Проверь файлы модели или установи приложение заново.",
          systemImage: "exclamationmark.triangle.fill")
          .font(.callout).foregroundStyle(palette.warning)
          .fixedSize(horizontal: false, vertical: true)
      }
      HStack(spacing: 9) {
        Image(systemName: "lock.fill").foregroundStyle(palette.mint)
          .font(.system(size: 14)).accessibilityHidden(true)
        Text("Речь обрабатывается на Mac.\nАудиозаписи не сохраняются.")
          .font(.system(size: 12)).foregroundStyle(palette.secondary).lineSpacing(1.5)
          .fixedSize(horizontal: false, vertical: true)
        Spacer()
        Button("Готово", action: status.finish)
          .buttonStyle(PulseButton(primary: true))
          .disabled(!status.canFinish)
      }
    }
    .foregroundStyle(palette.ink)
    .tint(palette.accent)
    .padding(.horizontal, 26).padding(.bottom, 23).padding(.top, 5)
    .frame(width: Self.width)
    .background(palette.surface.ignoresSafeArea())
    .onChange(of: status.testID) { test = "" }
  }

  private var heading: some View {
    HStack(spacing: 10) {
      Image(nsImage: PulseArt.icon)
        .resizable().interpolation(.high).frame(width: 68, height: 68)
        .accessibilityHidden(true)
      VStack(alignment: .leading, spacing: 5) {
        Text("DickTator").font(.system(size: 25, weight: .bold)).tracking(-0.6)
        let unavailable = disconnected && status.display == .ready
        HStack(spacing: 6) {
          Circle().frame(width: 7, height: 7).accessibilityHidden(true)
          Text(unavailable ? "Микрофон отключён" : status.display.title)
            .font(.system(size: 12, weight: .medium))
        }
        .foregroundStyle(unavailable ? palette.warning : status.display.color(palette))
      }
      Spacer(minLength: 4)
      HStack(spacing: 3) {
        ForEach(Language.allCases, id: \.rawValue) { language in
          let active = settings.language == language
          Button {
            settings.language = language
          } label: {
            Text(language.rawValue.uppercased())
              .font(.system(size: 13, weight: .semibold, design: .rounded))
              .frame(width: 44, height: 28)
              .foregroundStyle(active ? palette.onAccent : palette.secondary)
              .background(active ? palette.accent : .clear, in: RoundedRectangle(cornerRadius: 8))
              .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
          .help(language.name)
          .accessibilityLabel(language.name)
          .accessibilityAddTraits(active ? .isSelected : [])
        }
      }
      .padding(3)
      .background(palette.secondary.opacity(0.11), in: RoundedRectangle(cornerRadius: 10))
      .disabled(status.phase.busy)
      .accessibilityElement(children: .contain)
      .accessibilityLabel("Язык речи")
    }
    .padding(.leading, -6)
  }

  private var preferences: some View {
    let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
    return VStack(spacing: 0) {
      row("keyboard", "Клавиша диктовки") {
        Picker("Клавиша диктовки", selection: $settings.shortcut) {
          ForEach(Shortcut.allCases, id: \.rawValue) { Text($0.title).tag($0) }
        }
      }
      Divider().padding(.leading, 31)
      row("mic.fill", "Микрофон") {
        Picker("Микрофон", selection: $settings.device) {
          Text("Системный").tag("")
          ForEach(status.inputs, id: \.uid) { Text($0.name).tag($0.uid) }
          if disconnected { Text("Микрофон отключён").tag(settings.device) }
        }
      }
      Divider().padding(.leading, 31)
      HStack(spacing: 10) {
        symbol("text.cursor")
        Text("Вставлять автоматически")
        Spacer()
        Toggle("Вставлять автоматически", isOn: $settings.automaticInsertion)
          .labelsHidden().accessibilityLabel("Вставлять автоматически")
          .toggleStyle(.switch).controlSize(.small)
          .help("При выключенной вставке фразу можно скопировать с баннера в течение 30 секунд.")
      }.frame(height: 42)
    }
    .font(.system(size: 13, weight: .medium))
    .padding(.horizontal, 14)
    .background(palette.field, in: shape)
    .overlay(shape.strokeBorder(palette.secondary.opacity(contrast == .increased ? 0.85 : 0.2)))
    .disabled(status.phase.busy)
  }

  private func symbol(_ name: String) -> some View {
    Image(systemName: name)
      .font(.system(size: 15, weight: .medium))
      .frame(width: 21).foregroundStyle(palette.accent)
      .accessibilityHidden(true)
  }

  private func row<Control: View>(
    _ symbolName: String, _ label: String, @ViewBuilder control: () -> Control
  ) -> some View {
    HStack(spacing: 10) {
      symbol(symbolName)
      Text(label)
      Spacer(minLength: 8)
      control()
        .labelsHidden().accessibilityLabel(label)
        .pickerStyle(.menu).frame(width: 212, alignment: .trailing)
        .lineLimit(1).truncationMode(.middle)
    }.frame(height: 42)
  }

  private var editor: some View {
    VStack(alignment: .leading, spacing: 9) {
      HStack {
        Text("Проверка диктовки").font(.system(size: 15, weight: .semibold))
        Spacer()
        if !test.isEmpty {
          Button("Очистить") {
            test = ""
            focused = true
          }
          .buttonStyle(.plain).font(.system(size: 12, weight: .medium))
          .foregroundStyle(palette.accent)
          .disabled(status.phase.busy)
        }
      }
      HStack(spacing: 5) {
        Text("Удерживай")
        let listening = status.phase == .listening
        let key = settings.shortcut.title.lowercased()
        Text(key)
          .font(.system(size: 12, weight: .semibold))
          .padding(.horizontal, 7).frame(height: 22)
          .foregroundStyle(listening ? palette.onAccent : palette.ink)
          .background(
            listening ? palette.accent : palette.field, in: RoundedRectangle(cornerRadius: 5)
          )
          .overlay(
            RoundedRectangle(cornerRadius: 5)
              .strokeBorder(listening ? palette.accent : palette.secondary.opacity(0.35))
          )
          .accessibilityLabel(key.replacingOccurrences(of: "⌥", with: " Option"))
        Text("и отпусти после фразы.")
        Spacer()
        Text("Esc · отмена").font(.system(size: 12))
      }
      .font(.system(size: 13)).foregroundStyle(palette.secondary)
      .accessibilityElement(children: .combine)
      let prompt = settings.automaticInsertion
        ? "Поставь курсор сюда" : "Скопируй текст с баннера и вставь сюда"
      TextField(
        "", text: $test, prompt: Text(prompt).foregroundColor(palette.secondary), axis: .vertical
      )
      .textFieldStyle(.plain).font(.system(size: 14)).lineLimit(3...4)
      .accessibilityLabel("Поле для проверки диктовки")
      .focused($focused)
      .id(status.testID)
      .padding(12)
      .background(palette.field, in: RoundedRectangle(cornerRadius: 11))
      .contentShape(Rectangle()).onTapGesture { focused = true }
      .overlay {
        let active = focused && activity != .inactive
        RoundedRectangle(cornerRadius: 11)
          .strokeBorder(
            active ? palette.accent : palette.secondary.opacity(contrast == .increased ? 0.9 : 0.36),
            lineWidth: active ? 2 : 1)
      }
      .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: focused)
    }
  }

  private func access(
    _ title: String, _ detail: String, _ symbol: String, _ ok: Bool,
    _ action: String, _ handler: @escaping () -> Void
  ) -> some View {
    HStack(spacing: 11) {
      Image(systemName: symbol).font(.system(size: 17, weight: .medium))
        .frame(width: 22).foregroundStyle(ok ? palette.mint : palette.accent)
        .accessibilityHidden(true)
      VStack(alignment: .leading, spacing: 4) {
        Text(title).font(.system(size: 14, weight: .semibold))
        Text(detail).font(.system(size: 12)).foregroundStyle(palette.secondary)
          .fixedSize(horizontal: false, vertical: true)
      }
      Spacer(minLength: 0)
      if ok {
        Label("Есть доступ", systemImage: "checkmark.circle.fill")
          .font(.system(size: 12, weight: .medium)).foregroundStyle(palette.mint)
          .frame(minWidth: 104)
      } else {
        Button(action, action: handler).buttonStyle(PulseButton())
          .accessibilityLabel("\(action) — \(title)")
      }
    }
  }
}

final class WelcomeController: NSObject, NSWindowDelegate {
  let status = WelcomeStatus()
  private let settings: SettingsStore
  private var window: NSWindow?

  init(_ settings: SettingsStore) { self.settings = settings }

  func refresh() {
    status.refresh()
    if window?.isVisible == true { refreshInputs() }
  }
  private func refreshInputs() {
    let inputs = Microphone.available()
    if status.inputs != inputs { status.inputs = inputs }
  }
  func clearTest() { status.testID = UUID() }

  func show() {
    status.refresh()
    refreshInputs()
    if window == nil {
      let host = NSHostingController(rootView: WelcomeView(status: status, settings: settings))
      host.sizingOptions = [.preferredContentSize, .intrinsicContentSize]
      let w = NSWindow(contentViewController: host)
      w.styleMask = [.titled, .closable]
      w.title = "DickTator"
      w.titleVisibility = .hidden
      w.titlebarAppearsTransparent = true
      w.backgroundColor = PulsePalette.window
      w.isReleasedWhenClosed = false
      w.isRestorable = false
      w.delegate = self
      w.center()
      window = w
    }
    NSApp.activate(ignoringOtherApps: true)
    window?.makeKeyAndOrderFront(nil)
  }
  func close() { window?.close() }
  func windowWillClose(_ notification: Notification) { window = nil }
}

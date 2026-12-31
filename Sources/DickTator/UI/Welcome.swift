import AppKit
import Core
import SwiftUI

final class WelcomeStatus: ObservableObject {
  @Published var mic = PermissionManager.microphone
  @Published var ax = PermissionManager.accessibility
  @Published var inputs: [Microphone] = []
  @Published var testID = UUID()
  @Published var studioWorking = false
  @Published var streamStatus: String?
  @Published var phase: PulseStatus = .loading
  var finish: () -> Void = {}
  var openStudio: () -> Void = {}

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

private extension Shortcut {
  var spokenTitle: String {
    title.replacingOccurrences(of: "⌥", with: "Option")
      .replacingOccurrences(of: "⌃", with: "Control")
      .replacingOccurrences(of: "⌘", with: "Command")
      .replacingOccurrences(of: "⇧", with: "Shift")
  }
}

struct WelcomeView: View {
  static let width: CGFloat = 500
  @ObservedObject var status: WelcomeStatus
  @ObservedObject var settings: SettingsStore
  var embedded = false
  @State private var test = ""
  @FocusState private var focused: Bool
  @Environment(\.controlActiveState) private var activity
  @Environment(\.colorScheme) private var scheme
  @Environment(\.colorSchemeContrast) private var contrast
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  private var palette: PulsePalette { PulsePalette(scheme) }
  private var selectedInput: Microphone? {
    status.inputs.first { $0.uid == settings.device }
  }
  private var disconnected: Bool { !settings.device.isEmpty && selectedInput == nil }
  private var microphoneName: String {
    settings.device.isEmpty ? "Системный" : selectedInput?.name ?? "Микрофон отключён"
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
      HStack(alignment: .top, spacing: 9) {
        Image(systemName: "lock.fill").foregroundStyle(palette.mint)
          .font(.system(size: 14)).accessibilityHidden(true)
        Text("Диктовка и субтитры держат звук только в памяти.\n«Запись» сохраняет WAV и текст в выбранную папку.")
          .font(.system(size: 12)).foregroundStyle(palette.secondary).lineSpacing(1.5)
          .fixedSize(horizontal: false, vertical: true)
      }
      HStack {
        if !embedded {
          Button(action: status.openStudio) {
            Label("Открыть студию", systemImage: "waveform")
          }.buttonStyle(PulseButton())
        }
        Spacer()
        Button("Готово", action: status.finish)
          .buttonStyle(PulseButton(primary: true))
          .disabled(!status.canFinish)
      }
    }
    .foregroundStyle(palette.ink)
    .tint(palette.accent)
    .padding(.horizontal, 26).padding(.bottom, 23).padding(.top, 5)
    .frame(width: embedded ? nil : Self.width)
    .frame(maxWidth: embedded ? 640 : nil)
    .background { if !embedded { StudioBackdrop() } }
    .onChange(of: status.testID) { test = "" }
  }

  private var heading: some View {
    HStack(spacing: 10) {
      if !embedded {
        Image(nsImage: PulseArt.icon)
          .resizable().interpolation(.high).frame(width: 68, height: 68)
          .accessibilityHidden(true)
      }
      VStack(alignment: .leading, spacing: 5) {
        Text(embedded ? "Диктовка" : "DickTator").font(.system(size: 25, weight: .bold)).tracking(-0.6)
        let unavailable = disconnected && status.display == .ready
        HStack(spacing: 6) {
          StudioLamp(color: status.streamStatus != nil ? palette.accent :
                      unavailable ? palette.warning : status.display.color(palette), diameter: 6)
          Text(status.streamStatus ?? (unavailable ? "Микрофон отключён" : status.display.title))
            .font(.system(size: 12, weight: .medium))
        }
        .foregroundStyle(status.streamStatus != nil ? palette.accent :
                         unavailable ? palette.warning : status.display.color(palette))
      }
      Spacer(minLength: 4)
      StudioLanguage(language: $settings.language, large: true).disabled(status.phase.busy)
    }
    .padding(.leading, embedded ? 0 : -6)
  }

  private var preferences: some View {
    VStack(spacing: 0) {
      row("keyboard", "Клавиша диктовки") {
        Picker("Клавиша диктовки", selection: $settings.shortcut) {
          ForEach(Shortcut.allCases, id: \.rawValue) { Text($0.title).tag($0) }
        }
        .accessibilityValue(settings.shortcut.spokenTitle)
      }
      Divider().padding(.leading, 37)
      row("mic.fill", "Микрофон") {
        Picker("Микрофон", selection: $settings.device) {
          Text("Системный").tag("")
          ForEach(status.inputs, id: \.uid) { Text($0.name).tag($0.uid) }
          if disconnected { Text("Микрофон отключён").tag(settings.device) }
        }
        .help(microphoneName).accessibilityValue(microphoneName)
      }
      Divider().padding(.leading, 37)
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
    .modifier(StudioCard())
    .disabled(status.phase.busy)
  }

  private func symbol(_ name: String) -> some View {
    StudioSymbol(name: name, color: palette.accent, size: 27)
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
      if status.streamStatus != nil {
        Label("Для диктовки останови запись или субтитры.", systemImage: "info.circle")
          .font(.system(size: 13)).foregroundStyle(palette.warning).frame(minHeight: 22)
      } else { shortcutHint }
      testField
    }
  }

  private var shortcutHint: some View {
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
        .accessibilityLabel(settings.shortcut.spokenTitle)
      Spacer()
      Text("Esc — отмена").font(.system(size: 12))
    }
    .font(.system(size: 13)).foregroundStyle(palette.secondary)
    .accessibilityElement(children: .combine)
    .help("Удерживай клавишу, пока говоришь. Отпусти для завершения или нажми Esc для отмены.")
  }

  private var testField: some View {
    let prompt = settings.automaticInsertion
      ? "Поставь курсор сюда" : "Скопируй текст с баннера и вставь сюда"
    // Resizing a native field after a long paste can leave the caret below
    // the last visible line. Keep the field and the compact window steady.
    return TextField("", text: $test, axis: .vertical)
      .textFieldStyle(.plain).font(.system(size: 14))
      .lineLimit(3, reservesSpace: true).clipped()
      .overlay(alignment: .topLeading) {
        if test.isEmpty {
          Text(prompt).font(.system(size: 14)).foregroundStyle(palette.secondary)
            .allowsHitTesting(false).accessibilityHidden(true)
        }
      }
      .accessibilityLabel("Поле для проверки диктовки").accessibilityHint(prompt)
      .focused($focused)
      .id(status.testID)
      .padding(12)
      .background(palette.field, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
      .contentShape(Rectangle()).onTapGesture { focused = true }
      .overlay {
        let active = focused && activity != .inactive
        RoundedRectangle(cornerRadius: 16, style: .continuous)
          .strokeBorder(
            active ? palette.accent : palette.secondary.opacity(contrast == .increased ? 0.9 : 0.36),
            lineWidth: active ? 2 : 1)
          .allowsHitTesting(false)
      }
      .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: focused)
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

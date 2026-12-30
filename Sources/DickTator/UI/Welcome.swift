import AppKit
import SwiftUI

final class WelcomeStatus: ObservableObject {
  @Published var mic = PermissionManager.microphone
  @Published var ax = PermissionManager.accessibility
  @Published var key = ""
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
  @ObservedObject var status: WelcomeStatus
  @State private var test = ""
  @FocusState private var focused: Bool
  @Environment(\.controlActiveState) private var activity
  @Environment(\.colorScheme) private var scheme
  @Environment(\.colorSchemeContrast) private var contrast
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  private var palette: PulsePalette { PulsePalette(scheme) }

  var body: some View {
    VStack(alignment: .leading, spacing: 22) {
      HStack(spacing: 12) {
        Image(nsImage: PulseArt.icon)
          .resizable().interpolation(.high).frame(width: 76, height: 76)
          .accessibilityHidden(true)
        VStack(alignment: .leading, spacing: 4) {
          Text("DickTator").font(.system(size: 26, weight: .bold)).tracking(-0.65)
          Text("Говори вместо того, чтобы печатать.")
            .font(.system(size: 13)).foregroundStyle(palette.secondary)
        }
      }.padding(.leading, -7)
      VStack(spacing: 14) {
        access(
          "Микрофон", "Для записи при удержании клавиши.", "mic.fill",
          status.mic, "Разрешить", PermissionManager.requestMic)
        Divider().padding(.leading, 35)
        access(
          "Универсальный доступ", "Для горячей клавиши и вставки текста.", "keyboard",
          status.ax, "Настроить", PermissionManager.requestAccessibility)
      }
      VStack(alignment: .leading, spacing: 10) {
        Text("Попробуй диктовку").font(.system(size: 15, weight: .semibold))
        HStack(spacing: 5) {
          Text("Удерживай")
          let listening = status.phase == .listening
          Text(status.key)
            .font(.system(size: 12, weight: .semibold))
            .padding(.horizontal, 7).frame(height: 22)
            .foregroundStyle(listening ? palette.onAccent : palette.ink)
            .background(
              listening ? palette.accent : palette.field,
              in: RoundedRectangle(cornerRadius: 5)
            )
            .overlay(
              RoundedRectangle(cornerRadius: 5)
                .strokeBorder(listening ? palette.accent : palette.secondary.opacity(0.35))
            )
            .accessibilityLabel(status.key.replacingOccurrences(of: "⌥", with: " Option"))
          Text("и отпусти после фразы.")
        }
        .font(.system(size: 13)).foregroundStyle(palette.secondary)
        .accessibilityElement(children: .combine)
        TextField(
          "", text: $test, prompt: Text("Поставь курсор сюда").foregroundColor(palette.secondary),
          axis: .vertical
        )
        .textFieldStyle(.plain)
        .font(.system(size: 14)).lineLimit(3...4)
        .accessibilityLabel("Поле для проверки диктовки")
        .focused($focused)
        .padding(12)
        .background(palette.field, in: RoundedRectangle(cornerRadius: 11))
        .contentShape(Rectangle())
        .onTapGesture { focused = true }
        .overlay {
          let active = focused && activity != .inactive
          RoundedRectangle(cornerRadius: 11)
            .strokeBorder(
              active
                ? palette.accent : palette.secondary.opacity(contrast == .increased ? 0.9 : 0.36),
              lineWidth: active ? 2 : 1)
        }
        .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: focused)
      }
      HStack(spacing: 10) {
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
      if status.phase == .loading || status.phase == .modelError {
        Label(
          status.phase == .loading
            ? "Подготовка модели…" : "Проверь файлы модели и запусти Build.command.",
          systemImage: status.phase == .loading ? "hourglass" : "exclamationmark.triangle.fill"
        )
        .font(.callout)
        .foregroundStyle(status.phase.color(palette))
        .fixedSize(horizontal: false, vertical: true)
      }
    }
    .foregroundStyle(palette.ink)
    .tint(palette.accent)
    .padding(.horizontal, 28).padding(.bottom, 25).padding(.top, 6)
    .frame(width: 468)
    .background(palette.surface.ignoresSafeArea())
  }

  private func access(
    _ title: String, _ detail: String, _ symbol: String, _ ok: Bool,
    _ action: String, _ handler: @escaping () -> Void
  ) -> some View {
    HStack(spacing: 11) {
      Image(systemName: symbol).font(.system(size: 17, weight: .medium))
        .frame(width: 24).foregroundStyle(ok ? palette.mint : palette.accent)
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
  private var window: NSWindow?

  func show(_ key: String) {
    status.key = key
    status.refresh()
    if window == nil {
      let host = NSHostingController(rootView: WelcomeView(status: status))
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

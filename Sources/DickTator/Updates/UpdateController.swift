import AppKit
import SwiftUI

@MainActor
final class UpdateController: NSObject, NSWindowDelegate, ObservableObject {
  @Published var state: UpdateState = .checking
  let current: String
  private let status: WelcomeStatus
  private var window: NSWindow?
  private var requestID = UUID()
  private var task: URLSessionDownloadTask?

  init(
    status: WelcomeStatus,
    current: String = GitHubUpdate.installed
  ) {
    self.status = status
    self.current = current
  }

  func show() {
    if window == nil {
      let host = NSHostingController(rootView: UpdateView(model: self, status: status))
      let panel = NSWindow(contentViewController: host)
      panel.styleMask = [.titled, .closable]
      panel.title = "Обновление DickTator"
      panel.titleVisibility = .hidden
      panel.titlebarAppearsTransparent = true
      panel.backgroundColor = PulsePalette.window
      panel.isRestorable = false
      panel.isReleasedWhenClosed = false
      panel.delegate = self
      panel.center()
      window = panel
      check()
    }
    NSApp.activate(ignoringOtherApps: true)
    window?.makeKeyAndOrderFront(nil)
  }

  func check() {
    state = .checking
    begin(.check(current: current))
  }

  func download(_ update: GitHubUpdate) {
    guard state == .available(update) else { return }
    state = .downloading(0)
    begin(.download(update, folder: .downloadsDirectory))
  }

  private func begin(_ request: GitHubTransfer.Request) {
    invalidate()
    let id = requestID
    task = GitHubTransfer(request) { [weak self] next in
      DispatchQueue.main.async {
        guard let self, self.requestID == id else { return }
        self.state = next
      }
    }.start()
  }

  func install() {
    guard case .ready(let update, let file) = state, !status.holdsInstallation else { return }
    // A file in Downloads may have changed since we last checked it.
    state = .verifying
    let id = requestID
    Task {
      let valid = await Task.detached(priority: .userInitiated) {
        (try? update.verify(file)) != nil
      }.value
      guard id == requestID else { return }
      guard valid else {
        state = .failed(.integrity)
        return
      }
      guard !status.holdsInstallation else {
        state = .ready(update, file)
        return
      }
      guard NSWorkspace.shared.open(file) else {
        state = .failed(.open)
        return
      }
      NSApp.terminate(nil)
    }
  }

  func dismiss() { window?.close() }

  func windowWillClose(_ notification: Notification) {
    invalidate()
    window = nil
  }

  private func invalidate() {
    requestID = UUID()
    task?.cancel()
    task = nil
  }
}

extension WelcomeStatus {
  var holdsInstallation: Bool { studioWorking || phase.holdsDictation }
}

extension PulseStatus {
  var holdsDictation: Bool { busy || self == .manual || self == .verify }
}

extension UpdateError {
  fileprivate var message: String {
    switch self {
    case .network: return "Проверь подключение к интернету и попробуй снова."
    case .rateLimited: return "GitHub временно ограничил запросы. Повтори проверку позже."
    case .invalidRelease: return "Не удалось подтвердить версию или данные установщика на GitHub."
    case .integrity: return "Размер или контрольная сумма не совпали. Не открывай этот файл."
    case .storage: return "Проверь свободное место и доступ к папке «Загрузки»."
    case .open: return "Открой проверенный образ вручную из папки «Загрузки»."
    }
  }
}

struct UpdateView: View {
  @ObservedObject var model: UpdateController
  @ObservedObject var status: WelcomeStatus
  @Environment(\.colorScheme) var scheme
  private var palette: PulsePalette { PulsePalette(scheme) }

  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      HStack(spacing: 12) {
        Image(nsImage: PulseArt.icon)
          .resizable().interpolation(.high).frame(width: 56, height: 56)
          .accessibilityHidden(true)
        VStack(alignment: .leading, spacing: 3) {
          Text("DickTator").font(.system(size: 24, weight: .bold))
          Text("Установлена версия \(model.current)").foregroundStyle(palette.secondary)
        }
      }
      Divider()
      content
      Spacer(minLength: 0)
      HStack(spacing: 10) {
        Link("GitHub ↗", destination: GitHubUpdate.releases)
          .foregroundStyle(palette.secondary).accessibilityLabel("Релизы на GitHub")
        Spacer()
        actions
      }
    }
    .font(.system(size: 13))
    .padding(.horizontal, 24).padding(.bottom, 22).padding(.top, 6)
    .frame(width: 466, height: 298, alignment: .topLeading)
    .background { StudioBackdrop() }.foregroundStyle(palette.ink)
    .tint(palette.accent)
  }

  private func info(_ title: String, _ detail: String, color: Color? = nil) -> some View {
    VStack(alignment: .leading, spacing: 7) {
      Text(title).font(.system(size: 17, weight: .semibold)).foregroundStyle(color ?? palette.ink)
      Text(detail).foregroundStyle(palette.secondary).lineSpacing(2)
        .fixedSize(horizontal: false, vertical: true)
    }
  }

  @ViewBuilder private var content: some View {
    switch model.state {
    case .checking:
      info("Проверяю обновления…", "Ищу последнюю стабильную версию на GitHub.")
      ProgressView().progressViewStyle(.linear)
    case .current:
      info("Обновлений нет", "У тебя уже актуальная версия DickTator.", color: palette.mint)
    case .available(let update):
      let size = ByteCountFormatter.string(fromByteCount: update.size, countStyle: .file)
      info(
        "Доступна версия \(update.version)",
        "Установщик с GitHub (\(size)) сохранится в «Загрузках». Перед открытием я проверю размер и SHA-256."
      )
    case .downloading(let percent):
      info("Загружаю обновление · \(percent)%", "Закрой окно, чтобы отменить загрузку.")
      GeometryReader { available in
        Capsule().fill(palette.secondary.opacity(0.18))
          .overlay(alignment: .leading) {
            Capsule().fill(palette.mint)
              .frame(width: available.size.width * CGFloat(percent) / 100)
          }
      }
      .frame(height: 8)
      .accessibilityElement()
      .accessibilityLabel("Загрузка обновления")
      .accessibilityValue("\(percent)%")
    case .verifying:
      info("Проверяю установщик…", "Сверяю размер файла и контрольную сумму SHA-256.")
      ProgressView().progressViewStyle(.linear)
    case .ready(let update, _):
      info(
        "Версия \(update.version) готова к установке",
        status.holdsInstallation
          ? "Сначала заверши обработку и сохрани результат. Проверенный образ уже в «Загрузках»."
          : "DickTator закроется. Перетащи значок в «Программы», подтверди замену и снова запусти приложение.",
        color: palette.mint)
    case .failed(let error):
      info("Обновление приостановлено", error.message, color: palette.warning)
    }
  }

  @ViewBuilder private var actions: some View {
    switch model.state {
    case .checking, .downloading, .verifying:
      Button("Отменить", action: model.dismiss).buttonStyle(PulseButton(compact: true))
    case .current:
      Button("Готово", action: model.dismiss).buttonStyle(PulseButton(primary: true))
    case .available(let update):
      Button("Позже", action: model.dismiss).buttonStyle(PulseButton(compact: true))
      Button("Скачать DMG") { model.download(update) }
        .buttonStyle(PulseButton(primary: true)).fixedSize()
    case .ready:
      Button("Позже", action: model.dismiss).buttonStyle(PulseButton(compact: true))
      Button("Открыть DMG и выйти", action: model.install)
        .buttonStyle(PulseButton(primary: true)).fixedSize().disabled(status.holdsInstallation)
    case .failed:
      Button("Закрыть", action: model.dismiss).buttonStyle(PulseButton(compact: true))
      Button("Повторить", action: model.check).buttonStyle(PulseButton(primary: true))
    }
  }
}

import AppKit
import Core
import SwiftUI

extension PulsePalette {
  var rail: Color { Color(rgb: dark ? 0x191625 : 0xF0EDF6) }
  var border: Color { Color(rgb: dark ? 0x3C374D : 0xE0DCE9) }
  var current: Color { Color(rgb: dark ? 0x442939 : 0xFCE0EB) }
  static let pink = Color(rgb: 0xFF93AF)
  static let sea = Color(rgb: 0x72F3D6)
  static let plum = Color(rgb: 0x241D37)
}

struct StudioCard: ViewModifier {
  @Environment(\.colorScheme) private var scheme
  func body(content: Content) -> some View {
    let p = PulsePalette(scheme)
    let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)
    content.background(p.field, in: shape)
      .overlay { shape.strokeBorder(p.border) }
  }
}

struct StudioView: View {
  static let minimum = NSSize(width: 854, height: 636)
  static let ideal = NSSize(width: 990, height: 704)
  @ObservedObject var studio: StudioWorkspace
  @Environment(\.colorScheme) private var theme
  private var p: PulsePalette { PulsePalette(theme) }

  var body: some View {
    HStack(spacing: 0) {
      rail
      p.border.frame(width: 1)
      if studio.page == .dictation {
        ScrollView {
          WelcomeView(status: studio.status, settings: studio.settings, embedded: true)
            .padding(.top, 22)
            .frame(maxWidth: .infinity)
        }
      } else if let job = studio.jobs[studio.page] {
        StudioDesk(job: job)
          .id(studio.page)
      }
    }
    .font(.system(size: 13))
    .foregroundStyle(p.ink)
    .tint(p.accent)
    .background(p.surface.ignoresSafeArea())
    .frame(minWidth: Self.minimum.width, minHeight: Self.minimum.height)
    .dropDestination(for: URL.self) { urls, _ in
      guard urls.count == 1, urls[0].isFileURL else { return false }
      studio.openFiles(urls)
      return true
    }
  }

  private var rail: some View {
    VStack(alignment: .leading, spacing: 6) {
      HStack(spacing: 9) {
        Image(nsImage: PulseArt.icon).resizable().interpolation(.high).frame(width: 46, height: 46)
          .accessibilityHidden(true)
        Text("DickTator").font(.system(size: 20, weight: .bold)).tracking(-0.6)
      }
      .padding(.leading, 3).padding(.bottom, 19)
      ForEach(StudioPage.allCases, id: \.self) { page in
        if page == .dictation { Divider().padding(.vertical, 7).padding(.horizontal, 11) }
        let selected = studio.page == page
        let active = studio.jobs[page]?.running == true
        Button { studio.select(page) } label: {
          HStack(spacing: 12) {
            Image(systemName: page.symbol).font(.system(size: 16, weight: .medium))
              .frame(width: 20).accessibilityHidden(true)
            Text(page.title).font(.system(size: 14, weight: selected ? .semibold : .medium))
            Spacer(minLength: 1)
            if active {
              Circle().fill(p.accent).frame(width: 8, height: 8).accessibilityLabel("Активно")
            }
          }
          .foregroundStyle(selected ? p.accent : p.ink)
          .padding(.horizontal, 13).frame(height: 41)
          .background(selected ? p.current : .clear, in: RoundedRectangle(cornerRadius: 10))
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .keyboardShortcut(key(page), modifiers: [.command])
      }
      Spacer(minLength: 12)
      HStack(spacing: 9) {
        Image(systemName: "lock.fill").font(.system(size: 14, weight: .medium)).foregroundStyle(p.mint)
        VStack(alignment: .leading, spacing: 3) {
          Text("На устройстве").fontWeight(.semibold).foregroundStyle(p.mint)
          Text("Аудио и перевод").font(.system(size: 12)).foregroundStyle(p.secondary)
        }
      }
      .padding(.horizontal, 13).padding(.bottom, 12)
      Divider().padding(.horizontal, 11)
      Button(action: studio.hide) {
        Label("Свернуть в меню", systemImage: "menubar.arrow.up.rectangle")
          .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 10)
          .contentShape(Rectangle())
      }
      .buttonStyle(.plain).foregroundStyle(p.secondary).padding(.horizontal, 11)
      .help("Закрыть окно. Запись продолжится в строке меню.")
    }
    .padding(.horizontal, 13).padding(.top, 21).padding(.bottom, 12)
    .frame(width: 199).background(p.rail.ignoresSafeArea())
  }
  private func key(_ page: StudioPage) -> KeyEquivalent {
    switch page {
    case .record: return "1"
    case .live: return "2"
    case .file: return "3"
    case .text: return "4"
    case .dictation: return "5"
    }
  }
}

struct StudioDesk: View {
  @ObservedObject var job: StudioJob
  @Environment(\.colorScheme) private var theme
  private var p: PulsePalette { PulsePalette(theme) }
  @State private var targeting = false
  @FocusState private var inputFocused: Bool
  private var subtitle: String {
    switch job.page {
    case .record: return "Для каждого источника создаётся отдельная дорожка WAV."
    case .live: return "Речь видна сразу. Аудио на диск не записывается."
    case .file:
      if job.expanded, let name = job.fileLabel {
        return name + "  ·  " + StudioSnapshot.timestamp(job.snapshot.durationMs)
      }
      return "Открой медиафайл, субтитры или сохранённый проект."
    case .text: return "Русский и английский в обе стороны, без сети."
    case .dictation: return ""
    }
  }
  private var locked: Bool { job.running || job.saving }

  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      HStack(alignment: .center, spacing: 8) {
        VStack(alignment: .leading, spacing: 5) {
          Text(job.page.title).font(.system(size: 27, weight: .bold)).tracking(-0.65)
          Text(subtitle).font(.system(size: 13)).foregroundStyle(p.secondary)
            .lineLimit(1).truncationMode(.middle)
        }
        Spacer(minLength: 0)
        if job.page == .record && !job.expanded {
          Button(action: job.setOutputFolder) {
            Label(job.output.lastPathComponent.isEmpty ? "Папка" : job.output.lastPathComponent,
                  systemImage: "folder")
              .truncationMode(.middle).frame(maxWidth: 142)
          }
          .buttonStyle(PulseButton(compact: true)).disabled(locked)
          .help("Папка записи · " + job.output.path)
          .accessibilityLabel("Папка записи · " + job.output.lastPathComponent)
        }
      }
      if !job.expanded {
        if job.page.streams {
          StudioTransport(job: job)
          StudioMixer(job: job)
        } else if job.page == .file { fileInput }
        else { textInput }
      }
      if let text = job.feedback { feedback(text) }
      StudioResult(job: job)
    }
    .padding(.horizontal, 27).padding(.top, 23).padding(.bottom, 24)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
  }

  private func feedback(_ text: String) -> some View {
    HStack(spacing: 8) {
      Image(systemName: job.confirmed ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
      Text(text)
        .fixedSize(horizontal: false, vertical: true).font(.system(size: 12, weight: .medium))
      Spacer(minLength: 0)
      if job.confirmed && job.wavFolder != nil {
        Button("Открыть папку WAV", action: job.showWavFolder)
          .buttonStyle(.plain).foregroundStyle(p.accent).font(.system(size: 12, weight: .medium))
      }
      if job.error.contains("микрофон") && !PermissionManager.microphone {
        Button("Настройки", action: PermissionManager.requestMic)
          .buttonStyle(PulseButton(compact: true))
      }
      Button(action: job.dismissFeedback) {
        Image(systemName: "xmark").frame(width: 18, height: 18)
      }
      .buttonStyle(.plain).accessibilityLabel("Закрыть сообщение")
    }
    .foregroundStyle(job.confirmed ? p.mint : p.warning)
  }

  private var fileInput: some View {
    VStack(spacing: 14) {
      Button(action: job.chooseAudio) {
        VStack(spacing: 8) {
          Image(systemName: job.file == nil ? "tray.and.arrow.down" :
                  job.isSubtitle ? "captions.bubble" : "waveform.badge.checkmark")
            .font(.system(size: 28, weight: .medium)).foregroundStyle(p.accent).frame(height: 34)
          Text(job.fileLabel ?? "Перетащи файл или нажми, чтобы выбрать")
            .font(.system(size: 15, weight: .semibold)).lineLimit(1).truncationMode(.middle)
          Text(job.file == nil ? "WAV, MP3, M4A, MP4, MKV, FLAC, OGG, Opus, WebM, SRT, VTT, .dicktator"
               : job.probing ? "Ищу аудиодорожки…" : "Выбрать другой файл")
            .foregroundStyle(p.secondary)
        }
        .frame(maxWidth: .infinity).padding(20)
        .background(targeting ? p.current : p.field, in: RoundedRectangle(cornerRadius: 14))
        .overlay {
          RoundedRectangle(cornerRadius: 14)
            .strokeBorder(p.accent.opacity(targeting ? 1 : 0.48),
                          style: .init(lineWidth: 1.5, dash: [6, 4]))
        }
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain).disabled(locked)
      .dropDestination(for: URL.self) { urls, _ in
        guard urls.count == 1, let url = urls.first, !locked else { return false }
        job.selectAudio(url)
        return true
      } isTargeted: { targeting = $0 }
      if job.mediaTracks.count > 1 {
        HStack(spacing: 14) {
          Text("Звук файла").fontWeight(.medium)
          Picker("Звук файла", selection: Binding(get: { job.selectedTrack },
                 set: { if let id = $0 { job.chooseTrack(id) } })) {
            Text("Выбери дорожку для распознавания").tag(UInt32?.none).disabled(true)
            ForEach(job.mediaTracks) { stream in
              Text(stream.label).tag(Optional(stream.id))
            }
          }
          .labelsHidden().disabled(locked)
          .help("Распознавание и прослушивание используют только выбранную дорожку")
        }
      }
      HStack(spacing: 14) {
        if job.isProject {
          Label("Проект DickTator", systemImage: "waveform.path")
          Text("Без повторного распознавания").foregroundStyle(p.secondary)
        } else {
          Text(job.isSubtitle ? "Язык текста" : "Язык речи").fontWeight(.medium)
          StudioLanguage(language: $job.language).disabled(locked)
          Toggle("Перевод", isOn: $job.translate).toggleStyle(.switch).controlSize(.small)
            .disabled(locked)
        }
        Spacer()
        action
      }
    }
  }

  private var textInput: some View {
    VStack(alignment: .leading, spacing: 13) {
      HStack(spacing: 12) {
        Text(job.language.name).font(.system(size: 15, weight: .semibold))
        Button(action: job.swap) {
          Image(systemName: "arrow.left.arrow.right").fontWeight(.semibold).frame(width: 26)
        }
        .buttonStyle(PulseButton(compact: true)).disabled(locked)
        .help("Поменять языки местами").accessibilityLabel("Поменять языки местами")
        Text(job.language == .russian ? "Английский" : "Русский").font(.system(size: 15, weight: .semibold))
        Toggle("Авто", isOn: $job.automaticLanguage)
          .toggleStyle(.switch).controlSize(.small).disabled(locked)
          .help("Определять направление перевода по введённому тексту")
          .accessibilityLabel("Автоматический выбор языка текста")
        Spacer()
        if !job.input.isEmpty {
          Button("Очистить") { job.input = ""; job.clear() }
            .buttonStyle(.plain).foregroundStyle(p.secondary).disabled(locked)
        }
        action
      }
      ZStack(alignment: .topLeading) {
        if job.input.isEmpty { Text("Введи текст…").padding(.leading, 5).foregroundStyle(p.secondary) }
        TextEditor(text: $job.input)
          .scrollContentBackground(.hidden)
          .disabled(locked)
          .focused($inputFocused)
          .accessibilityLabel("Исходный текст")
          .onChange(of: job.input) {
            if !job.running && job.snapshot.done { job.clear() }
          }
      }
      .font(.system(size: 16)).lineSpacing(3)
      .padding(15).frame(minHeight: 118, idealHeight: 166, maxHeight: 300)
      .modifier(StudioCard())
      .overlay {
        if inputFocused { RoundedRectangle(cornerRadius: 14).strokeBorder(p.accent, lineWidth: 1.5) }
      }
    }
  }

  @ViewBuilder private var action: some View {
    if job.running {
      HStack(spacing: 9) {
        if let value = job.snapshot.progress {
          Text("\(value)%").monospacedDigit().foregroundStyle(p.secondary)
        } else { ProgressView().controlSize(.small) }
        Button("Отмена", action: job.stop).buttonStyle(PulseButton()).disabled(job.stopping)
      }
    } else {
      Button(job.actionTitle, action: job.start)
        .buttonStyle(PulseButton(primary: true))
        .disabled(job.saving || (job.page == .file ? !job.canProcessFile
          : job.input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
        .keyboardShortcut(.return, modifiers: .command)
    }
  }
}

struct StudioLanguage: View {
  @Binding var language: Language
  @Environment(\.colorScheme) private var theme
  @Environment(\.isEnabled) private var enabled
  var body: some View {
    let p = PulsePalette(theme)
    HStack(spacing: 2) {
      ForEach(Language.allCases, id: \.rawValue) { option in
        let selected = option == language
        Button { language = option } label: {
          Text(option.rawValue.uppercased()).font(.system(size: 12, weight: .semibold))
            .frame(width: 37, height: 24)
            .foregroundStyle(selected ? p.onAccent : p.secondary)
            .background(selected ? p.accent : .clear, in: RoundedRectangle(cornerRadius: 6))
            .contentShape(Rectangle())
        }.buttonStyle(.plain).help(option.name).accessibilityLabel(option.name)
          .accessibilityAddTraits(selected ? .isSelected : [])
      }
    }
    .padding(2).background(p.secondary.opacity(0.12), in: RoundedRectangle(cornerRadius: 8))
    .accessibilityElement(children: .contain).accessibilityLabel("Язык речи")
  }
}

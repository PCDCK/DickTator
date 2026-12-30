import SwiftUI

struct StudioResult: View {
  @ObservedObject var job: StudioJob
  @Environment(\.colorScheme) private var theme
  private var p: PulsePalette { PulsePalette(theme) }
  private var isText: Bool { job.page == .text }
  private var cues: [StudioSnapshot.Cue] { job.running ? job.snapshot.recent : job.history }
  private var hasDraft: Bool { job.snapshot.meters.contains { !$0.draft.isEmpty } }

  var body: some View {
    VStack(spacing: 0) {
      HStack(spacing: 12) {
        Text(isText ? "Перевод" : "Расшифровка")
          .font(.system(size: 15, weight: .semibold))
        if job.running && job.snapshot.loading {
          ProgressView().controlSize(.small)
        }
        Spacer(minLength: 0)
        if job.hasResult {
          if !isText { copy(false) }
          if job.hasTranslation { copy(true) }
        }
        if !job.running {
          if job.snapshot.folder != nil {
            Button(action: job.openResult) {
              Label("Открыть папку", systemImage: "folder")
            }.buttonStyle(PulseButton(compact: true))
          } else if job.hasResult {
            Button(action: job.export) {
              Label(job.saving ? "Сохраняю…" : "Сохранить", systemImage: "square.and.arrow.down")
            }.buttonStyle(PulseButton(compact: true)).disabled(job.saving)
              .help(isText ? "Экспорт оригинала и перевода в TXT" : "Экспорт TXT, SRT и WebVTT")
          }
          if job.snapshot.done {
            Button(action: job.clear) {
              Image(systemName: "xmark").frame(width: 18, height: 24)
            }.buttonStyle(.plain).disabled(job.saving)
              .help("Очистить результат в окне").accessibilityLabel("Очистить результат")
          }
        }
      }
      .padding(.horizontal, 17).frame(height: 47)
      Divider()
      if cues.isEmpty && !hasDraft {
        placeholder
      } else if isText {
        ScrollView {
          Text(cues.map(\.translated).joined(separator: "\n"))
            .font(.system(size: 16)).lineSpacing(4).textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading).padding(16)
        }
      } else {
        transcript
      }
    }
    .frame(maxWidth: .infinity, minHeight: 108, maxHeight: .infinity)
    .modifier(StudioCard())
  }

  private func copy(_ translation: Bool) -> some View {
    Button { job.copy(translated: translation) } label: {
      let done = job.copied == translation
      Label(done ? "Готово" : (isText ? "Скопировать" : (translation ? "Перевод" : "Текст")),
            systemImage: done ? "checkmark" : "doc.on.doc")
        .font(.system(size: 12, weight: .medium)).foregroundStyle(done ? p.mint : p.accent)
    }
    .buttonStyle(.plain)
    .help(translation ? "Скопировать перевод" : "Скопировать текст")
    .accessibilityLabel(translation ? "Скопировать перевод" : "Скопировать текст")
  }
  private var placeholder: some View {
    let hint: String = {
      if job.snapshot.done { return "Нет распознанных фраз" }
      if job.snapshot.loading { return "Загружаю локальные модели…" }
      if job.snapshot.paused { return "На паузе" }
      if job.running { return job.page.streams ? "Ожидаю речь…" : job.activity }
      if isText { return "Здесь появится перевод" }
      if job.page == .file { return "После обработки можно сохранить текст и субтитры" }
      return job.translate ? "Здесь появятся речь и перевод" : "Здесь появится текст"
    }()
    return HStack(spacing: 10) {
      Image(systemName: isText ? "character.bubble" : "text.quote")
        .font(.system(size: 19, weight: .medium)).accessibilityHidden(true)
      Text(hint).font(.system(size: 13, weight: .medium))
    }
    .foregroundStyle(p.secondary)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private var transcript: some View {
    ScrollViewReader { scroller in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 15) {
          ForEach(Array(cues.enumerated()), id: \.offset) { _, cue in
            line(track: cue.track, time: cue.start, text: cue.original, translation: cue.translated)
          }
          ForEach(Array(job.snapshot.meters.enumerated()), id: \.offset) { i, meter in
            if !meter.draft.isEmpty {
              line(track: i, time: nil, text: meter.draft, translation: meter.translated)
            }
          }
          Color.clear.frame(height: 1).id("bottom")
        }
        .padding(.horizontal, 17).padding(.top, 14)
        .textSelection(.enabled)
      }
      .onChange(of: job.snapshot.count) {
        if job.running { scroller.scrollTo("bottom", anchor: .bottom) }
      }
      .onChange(of: job.snapshot.meters.map(\.draft)) {
        if job.running { scroller.scrollTo("bottom", anchor: .bottom) }
      }
    }
  }

  private func line(track: Int, time: Int?, text: String, translation: String) -> some View {
    HStack(alignment: .top, spacing: 14) {
      Text(time.map(StudioSnapshot.timestamp) ?? "•••")
        .font(.system(size: 11, weight: .medium, design: .monospaced))
        .frame(width: 59, alignment: .leading).foregroundStyle(p.secondary).padding(.top, 3)
      VStack(alignment: .leading, spacing: 4) {
        if job.tracks.count > 1 && job.tracks.indices.contains(track) {
          Text(job.tracks[track].name).font(.system(size: 11, weight: .semibold)).foregroundStyle(p.accent)
        }
        Text(text).foregroundStyle(time == nil ? p.secondary : p.ink)
        if !translation.isEmpty { Text(translation).foregroundStyle(p.mint) }
      }
      .font(.system(size: 14)).lineSpacing(2)
      .frame(maxWidth: .infinity, alignment: .leading)
    }
  }
}

struct StudioCaptions: View {
  @ObservedObject var job: StudioJob

  private var lines: (String, String) {
    if job.snapshot.paused { return ("Пауза", "") }
    let open = job.snapshot.meters.filter { !$0.draft.isEmpty }
    if !open.isEmpty {
      return (open.map(\.draft).joined(separator: "  ·  "),
              open.map(\.translated).filter { !$0.isEmpty }.joined(separator: "  ·  "))
    }
    if let cue = job.snapshot.recent.last, job.snapshot.durationMs - cue.end < 6500 {
      return (cue.original, cue.translated)
    }
    return (job.snapshot.loading ? "Подготовка…" : "Ожидаю речь…", "")
  }
  var body: some View {
    let (source, translated) = lines
    HStack(alignment: .center, spacing: 15) {
      VStack(spacing: 8) {
        Circle().fill(job.snapshot.paused ? PulsePalette.sea : PulsePalette.pink)
          .frame(width: 9, height: 9)
        Button(action: job.pause) {
          Image(systemName: job.snapshot.paused ? "play.fill" : "pause.fill")
            .frame(width: 23, height: 23)
        }.accessibilityLabel(job.snapshot.paused ? "Продолжить" : "Пауза")
        Button(action: job.stop) {
          Image(systemName: "stop.fill").frame(width: 23, height: 23)
        }.accessibilityLabel("Остановить")
      }
      VStack(spacing: 6) {
        Text(source).font(.system(size: 19, weight: .medium)).lineLimit(translated.isEmpty ? 4 : 2)
        if !translated.isEmpty {
          Text(translated).font(.system(size: 21, weight: .semibold)).lineLimit(2)
            .foregroundStyle(PulsePalette.sea)
        }
      }
      .multilineTextAlignment(.center).truncationMode(.head)
      .frame(maxWidth: .infinity)
      Button { job.floating = false } label: {
        Image(systemName: "xmark").frame(width: 24, height: 24)
      }
      .accessibilityLabel("Скрыть субтитры").help("Скрыть субтитры")
      .frame(maxHeight: .infinity, alignment: .top)
    }
    .buttonStyle(.plain).foregroundStyle(.white)
    .padding(.horizontal, 17).padding(.vertical, 14)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background(PulsePalette.plum.opacity(0.96), in: RoundedRectangle(cornerRadius: 18))
  }
}

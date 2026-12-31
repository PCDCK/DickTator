import SwiftUI

struct StudioResult: View {
  @ObservedObject var job: StudioJob
  @Environment(\.colorScheme) private var theme
  private var p: PulsePalette { PulsePalette(theme) }
  private var isText: Bool { job.page == .text }
  private var cues: [StudioSnapshot.Cue] {
    job.running ? job.snapshot.recent : job.history
  }
  private var hasDraft: Bool { job.snapshot.meters.contains { !$0.draft.isEmpty } }

  var body: some View {
    if let i = job.editing, job.history.indices.contains(i),
       job.tracks.indices.contains(job.history[i].track) {
      StudioEditor(job: job, index: i, cue: job.history[i], track: job.tracks[job.history[i].track])
    } else {
      ScrollViewReader { scroller in result(scroller) }
    }
  }

  private func result(_ scroller: ScrollViewProxy) -> some View {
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
              Label(job.saving && job.wavProgress == nil ? "Сохраняю…" : "Сохранить",
                    systemImage: "square.and.arrow.down")
            }.buttonStyle(PulseButton(compact: true)).disabled(job.saving)
              .help(isText ? "Экспорт оригинала и перевода в TXT" : "Экспорт TXT, SRT и WebVTT")
          }
          if !isText && job.snapshot.done && (job.hasResult || job.reviewable) {
            if job.expanded {
              Button(action: job.collapse) {
                Image(systemName: "arrow.down.right.and.arrow.up.left")
                  .frame(width: 20, height: 24)
              }
              .buttonStyle(.plain).keyboardShortcut(.cancelAction)
              .help("Свернуть расшифровку · Esc").accessibilityLabel("Свернуть расшифровку")
            } else {
              Button(action: job.expand) {
                Image(systemName: "arrow.up.left.and.arrow.down.right")
                  .frame(width: 20, height: 24)
              }
              .buttonStyle(.plain).keyboardShortcut("f", modifiers: .command)
              .help("Развернуть и найти фразу · ⌘F").accessibilityLabel("Развернуть и найти фразу")
            }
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
      if job.expanded {
        StudioSearch(job: job) { row in
          scroller.scrollTo(row, anchor: .center)
        }
        Divider()
      }
      if job.reviewable {
        StudioReview(job: job)
        Divider()
      }
      if (cues.isEmpty || job.matches?.isEmpty == true) && !hasDraft {
        placeholder
      } else if isText {
        ScrollView {
          Text(cues.map(\.translated).joined())
            .font(.system(size: 16)).lineSpacing(4).textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading).padding(16)
        }
      } else {
        transcript(scroller)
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
      if job.matches != nil { return "Совпадений нет" }
      if job.snapshot.done { return "Нет распознанных фраз" }
      if let hint = job.preparationHint { return hint }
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

  private func transcript(_ scroller: ScrollViewProxy) -> some View {
    let visible = cues
    let matches = job.running ? nil : job.matches
    return ScrollView {
      LazyVStack(alignment: .leading, spacing: 15) {
        ForEach(0..<(matches?.count ?? visible.count), id: \.self) { index in
          let cue = visible[matches?[index] ?? index]
          let current = job.atPlayhead(cue)
          HStack(alignment: .top) {
            line(track: cue.track, time: cue.start, text: cue.original,
                 translation: cue.translated, current: current)
            if job.expanded {
              Button { job.editVisible(at: index) } label: {
                Image(systemName: "pencil").frame(width: 24, height: 22)
                  .foregroundStyle(p.secondary)
              }.buttonStyle(.plain).disabled(job.saving)
                .help("Исправить фразу и перевод")
                .accessibilityLabel("Исправить фразу " + StudioSnapshot.timestamp(cue.start))
            }
          }
          .overlay {
            if index == job.locatedRow {
              RoundedRectangle(cornerRadius: 8).stroke(p.track(cue.track), lineWidth: 1)
                .padding(-6).allowsHitTesting(false)
            }
          }
          .background {
            if current {
              RoundedRectangle(cornerRadius: 8)
                .fill(p.track(cue.track).opacity(0.08)).padding(-7)
                .allowsHitTesting(false)
            }
          }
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
    .onChange(of: job.matches) {
      if !visible.isEmpty && matches?.isEmpty != true { scroller.scrollTo(0, anchor: .top) }
    }
  }

  private func line(track: Int, time: Int?, text: String, translation: String,
                    current: Bool = false) -> some View {
    HStack(alignment: .top, spacing: 14) {
      Group {
        if let time, job.reviewable {
          Button(StudioSnapshot.timestamp(time)) {
            job.seek(time, play: true)
          }.buttonStyle(.plain).foregroundStyle(current ? p.onAccent : p.track(track))
            .background {
              if current {
                RoundedRectangle(cornerRadius: 4).fill(p.track(track)).padding(-3)
              }
            }
            .accessibilityAddTraits(current ? .isSelected : [])
            .help("Слушать с этого момента")
            .accessibilityLabel("Слушать с " + StudioSnapshot.timestamp(time))
        } else {
          Text(time.map(StudioSnapshot.timestamp) ?? "•••").foregroundStyle(p.secondary)
        }
      }
      .font(.system(size: 11, weight: .medium, design: .monospaced))
      .frame(width: 59, alignment: .leading).padding(.top, 3)
      VStack(alignment: .leading, spacing: 4) {
        if job.tracks.count > 1 && job.tracks.indices.contains(track) {
          Text(job.tracks[track].name).font(.system(size: 11, weight: .semibold)).foregroundStyle(p.track(track))
        }
        Text(text).foregroundStyle(time == nil ? p.secondary : p.ink)
        if !translation.isEmpty { Text(translation).foregroundStyle(p.mint) }
      }
      .font(.system(size: 14)).lineSpacing(2)
      .frame(maxWidth: .infinity, alignment: .leading)
    }
  }
}

private struct StudioSearch: View {
  @ObservedObject var job: StudioJob
  @Environment(\.colorScheme) private var scheme
  let reveal: (Int) -> Void
  @FocusState private var searching: Bool

  var body: some View {
    let p = PulsePalette(scheme)
    HStack(spacing: 10) {
      Image(systemName: "magnifyingglass").foregroundStyle(p.secondary)
      TextField("Найти в тексте и переводе", text: $job.query)
        .textFieldStyle(.plain).focused($searching).disableAutocorrection(true)
        .accessibilityLabel("Найти в тексте и переводе")
      if !job.query.isEmpty {
        Button {
          job.query = ""
          searching = true
        } label: {
          Image(systemName: "xmark.circle.fill").foregroundStyle(p.secondary)
        }.buttonStyle(.plain).accessibilityLabel("Очистить поиск")
      }
      Text(job.noMatchOnTrack ? "Нет фраз на дорожке" : "\(job.matches?.count ?? job.history.count) / \(job.history.count)")
        .foregroundStyle(p.secondary).monospacedDigit()
        .help("Показано фраз из всей расшифровки. Копирование и экспорт включают весь текст.")
      if job.reviewable && job.hasResult {
        Button {
          if let row = job.locate() { reveal(row) }
        } label: {
          Label("К фразе", systemImage: "scope").foregroundStyle(p.accent)
        }.buttonStyle(.plain).keyboardShortcut("j", modifiers: .command)
          .disabled(job.searchPending || job.matches?.isEmpty == true)
          .help("Показать ближайшую фразу на выбранной дорожке с учётом поиска · ⌘J")
      }
      Button {
        job.editVisible(at: job.locatedRow ?? 0)
      } label: {
        Label("Правка", systemImage: "pencil").foregroundStyle(p.accent)
      }.buttonStyle(.plain).keyboardShortcut("e", modifiers: .command)
        .disabled(job.saving || job.searchPending || (job.matches?.isEmpty ?? job.history.isEmpty))
        .help("Исправить текст и перевод · ⌘E")
    }
    .font(.system(size: 13))
    .padding(.horizontal, 17).frame(height: 42)
    .onAppear { searching = true }
  }
}

struct StudioReview: View {
  @ObservedObject var job: StudioJob
  @Environment(\.colorScheme) private var scheme
  @State private var target: Int?
  @State private var resume = false

  var body: some View {
    let p = PulsePalette(scheme)
    let duration = job.snapshot.durationMs
    let current = target ?? job.positionMs
    let wide = job.expanded && job.editing == nil && !job.waveform.isEmpty
    return VStack(spacing: 0) {
      HStack(spacing: 10) {
        Button {
          if job.playing { job.pausePlayback() }
          else { job.seek(job.positionMs, play: true) }
        } label: {
          Image(systemName: job.playing ? "pause.fill" : "play.fill")
            .frame(width: 30, height: 27)
            .foregroundStyle(p.onAccent)
            .background(p.accent, in: RoundedRectangle(cornerRadius: 8))
        }.buttonStyle(.plain)
          .accessibilityLabel(job.playing ? "Пауза воспроизведения" : "Слушать запись")
          .help(job.playing ? "Пауза" : "Воспроизвести")
        if wide {
          Button { job.seek(max(0, job.positionMs - 5000)) } label: {
            Image(systemName: "gobackward.5").frame(width: 22, height: 27)
          }.buttonStyle(.plain).help("Назад на 5 секунд").accessibilityLabel("Назад на 5 секунд")
          Button {
            let end = min(job.positionMs + 5000, duration)
            job.seek(end, play: job.playing && end < duration)
          } label: {
            Image(systemName: "goforward.5").frame(width: 22, height: 27)
          }.buttonStyle(.plain).help("Вперёд на 5 секунд").accessibilityLabel("Вперёд на 5 секунд")
        }
        Text(StudioSnapshot.timestamp(current)).foregroundStyle(p.ink)
        if wide {
          Text("/").foregroundStyle(p.secondary)
        } else if !job.waveform.isEmpty {
          StudioTimeline(job: job, target: $target, expanded: false)
        } else {
          Slider(value: Binding(get: { Double(current) }, set: { target = Int($0) }),
                 in: 0...Double(max(1, duration))) { editing in
            if editing {
              resume = job.playing
              job.pausePlayback()
            } else {
              job.seek(target ?? job.positionMs, play: resume && current < duration)
              target = nil
            }
          }
          .tint(p.accent).accessibilityLabel("Позиция воспроизведения")
          .accessibilityValue(StudioSnapshot.timestamp(current))
        }
        Text(StudioSnapshot.timestamp(duration)).foregroundStyle(p.secondary)
        if wide { Spacer(minLength: 0) }
        if job.tracks.count > 1 {
          let name = job.tracks.indices.contains(job.solo) ? job.tracks[job.solo].name : "Все дорожки"
          Menu {
            Button("Все дорожки") { job.isolate(-1) }
            Divider()
            ForEach(Array(job.tracks.enumerated()), id: \.offset) { i, track in
              Button(track.name) { job.isolate(i) }
            }
          } label: {
            Text(name).lineLimit(1).truncationMode(.middle)
          }
          .menuStyle(.borderlessButton).frame(maxWidth: 154)
          .disabled(job.wavProgress != nil)
          .accessibilityLabel("Слушать · " + name).help("Выбери дорожку для прослушивания")
        }
        if job.editing == nil {
          Button(job.wavProgress.map { "Стоп \($0)%" } ?? "В WAV") { job.exportAudio() }
            .buttonStyle(PulseButton(compact: true))
            .disabled(job.saving && job.wavProgress == nil)
            .help(job.wavProgress == nil ? "Сохранить выбранный звук целиком в WAV" : "Остановить экспорт WAV")
        }
      }
      .font(.system(size: 12, weight: .medium)).monospacedDigit()
      .frame(height: 42)
      if wide {
        StudioTimeline(job: job, target: $target, expanded: true)
          .padding(.vertical, 8).padding(.horizontal, 10)
          .background(p.surface, in: RoundedRectangle(cornerRadius: 9))
          .padding(.top, 1).padding(.bottom, 11)
      }
    }
    .padding(.horizontal, 16)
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

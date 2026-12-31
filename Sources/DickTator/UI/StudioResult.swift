import AppKit
import SwiftUI

private extension StudioJob {
  var mutedInputs: Bool {
    page.streams && lanes.contains { $0.source != nil } &&
      lanes.allSatisfy { $0.source == nil || $0.muted }
  }
}

struct StudioResult: View {
  @ObservedObject var job: StudioJob
  @Environment(\.colorScheme) private var theme
  private var p: PulsePalette { PulsePalette(theme) }
  private var isText: Bool { job.page == .text }
  private var cues: [StudioSnapshot.Cue] {
    job.running ? job.snapshot.recent : job.history
  }
  // A local import publishes its last few cues while decoding the full
  // history. Opening at that tail first makes the transcript jump.
  private var opening: Bool {
    job.running && (job.isProject || (job.isSubtitle && !job.translate))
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
      if !opening, job.hasResult || job.snapshot.done || job.expanded || hasDraft {
        header
      }
      if job.expanded && job.hasResult {
        StudioSearch(job: job) { row in
          scroller.scrollTo(row, anchor: .center)
        }
      }
      if job.reviewable {
        StudioReview(job: job)
      }
      if opening || ((cues.isEmpty || job.matches?.isEmpty == true) && !hasDraft) {
        placeholder
      } else if isText {
        ScrollView {
          Text(cues.map(\.translated).joined())
            .font(.system(size: 16)).lineSpacing(4).textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 17).padding(.top, 5).padding(.bottom, 15)
        }
      } else {
        transcript(scroller)
      }
    }
    .frame(maxWidth: .infinity, minHeight: 108, maxHeight: .infinity)
    .modifier(StudioCard())
  }

  private var header: some View {
    HStack(spacing: 11) {
      Text(isText ? "Перевод" : "Расшифровка")
        .font(.system(size: 15, weight: .semibold))
      if job.running && job.snapshot.loading { ProgressView().controlSize(.small) }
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
              Image(systemName: "arrow.down.right.and.arrow.up.left").frame(width: 26, height: 28)
            }
            .buttonStyle(StudioPress()).keyboardShortcut(.cancelAction)
            .help("Свернуть расшифровку · Esc").accessibilityLabel("Свернуть расшифровку")
          } else {
            Button(action: job.expand) {
              Image(systemName: "arrow.up.left.and.arrow.down.right").frame(width: 26, height: 28)
            }
            .buttonStyle(StudioPress()).keyboardShortcut("f", modifiers: .command)
            .help("Развернуть и найти фразу · ⌘F").accessibilityLabel("Развернуть и найти фразу")
          }
        }
        if job.snapshot.done {
          Button(action: job.clear) {
            Image(systemName: "xmark").frame(width: 26, height: 28)
          }.buttonStyle(StudioPress()).disabled(job.saving)
            .help("Очистить результат в окне").accessibilityLabel("Очистить результат")
        }
      }
    }
    .padding(.leading, 17).padding(.trailing, job.running ? 17 : 12).frame(height: 45)
  }

  private func copy(_ translation: Bool) -> some View {
    let done = job.copied == translation
    let hint = translation ? "Скопировать перевод" : "Скопировать текст"
    return Button { job.copy(translated: translation) } label: {
      Label(done ? "Готово" : (isText ? "Скопировать" : (translation ? "Перевод" : "Текст")),
            systemImage: done ? "checkmark" : "doc.on.doc")
        .font(.system(size: 12, weight: .medium)).foregroundStyle(done ? p.mint : p.accent)
        .frame(minHeight: 28)
    }
    .buttonStyle(StudioPress())
    .help(hint)
    .accessibilityLabel(hint).accessibilityValue(done ? "Скопировано" : "")
  }

  private var placeholder: some View {
    let hint: String = {
      if opening { return job.activity }
      if job.matches != nil { return "Совпадений нет" }
      if job.snapshot.done { return "Нет распознанных фраз" }
      if let hint = job.preparationHint { return hint }
      if job.stopping { return job.activity }
      if job.snapshot.paused { return "На паузе" }
      if job.mutedInputs { return "Все дорожки заглушены" }
      if job.snapshot.loading { return "Загружаю локальные модели…" }
      if job.running { return job.page.streams ? "Ожидаю речь…" : job.activity }
      if isText { return job.language == .russian ? "Перевод на английский" : "Перевод на русский" }
      return job.translate ? "Текст и перевод появятся здесь" : "Здесь появится текст"
    }()
    return ViewThatFits(in: .vertical) {
      VStack(spacing: 13) {
        if job.running && job.snapshot.loading {
          ProgressView().controlSize(.small)
        } else if job.matches != nil {
          StudioSymbol(name: "magnifyingglass", color: p.violet, size: 40)
        } else if job.mutedInputs && !job.snapshot.done {
          StudioSymbol(name: "speaker.slash.fill", color: p.warning, size: 40)
        } else {
          StudioPlaceholder(symbol: isText ? "character.bubble" : "text.quote")
        }
        Text(hint).font(.system(size: 14, weight: .medium))
      }.padding(.vertical, 9)
      Text(hint).font(.system(size: 13, weight: .medium))
    }
    .padding(.horizontal, 12).multilineTextAlignment(.center)
    .foregroundStyle(p.secondary)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private func transcript(_ scroller: ScrollViewProxy) -> some View {
    let visible = cues
    let matches = job.running ? nil : job.matches
    return ScrollView {
      LazyVStack(alignment: .leading, spacing: 13) {
        ForEach(0..<(matches?.count ?? visible.count), id: \.self) { index in
          let cue = visible[matches?[index] ?? index]
          StudioPhrase(job: job, row: index, track: cue.track, name: name(cue.track),
                       time: cue.start, text: cue.original, translation: cue.translated,
                       reviewable: job.reviewable, expanded: job.expanded, saving: job.saving,
                       current: job.atPlayhead(cue), located: index == job.locatedRow)
        }
        ForEach(Array(job.snapshot.meters.enumerated()), id: \.offset) { i, meter in
          if !meter.draft.isEmpty {
            StudioPhrase(job: job, row: nil, track: i, name: name(i), time: nil,
                         text: meter.draft, translation: meter.translated)
          }
        }
        Color.clear.frame(height: 1).id("bottom")
      }
      .padding(.horizontal, 17).padding(.top, 9)
      .textSelection(.enabled)
    }
    .clipShape(UnevenRoundedRectangle(bottomLeadingRadius: 20, bottomTrailingRadius: 20))
    .onAppear {
      if job.running { scroller.scrollTo("bottom", anchor: .bottom) }
    }
    .onChange(of: job.snapshot.count) {
      if job.running { scroller.scrollTo("bottom", anchor: .bottom) }
    }
    .onChange(of: job.snapshot.meters) { before, after in
      guard job.running, !before.elementsEqual(after, by: {
        $0.draft == $1.draft && $0.translated == $1.translated
      }) else { return }
      scroller.scrollTo("bottom", anchor: .bottom)
    }
    .onChange(of: job.matches) {
      if !visible.isEmpty && matches?.isEmpty != true { scroller.scrollTo(0, anchor: .top) }
    }
  }

  private func name(_ track: Int) -> String? {
    guard job.tracks.count > 1, job.tracks.indices.contains(track) else { return nil }
    return job.tracks[track].name
  }
}

/// Two offset sheets echo the two languages without a permanent toolbar in
/// an empty transcript.
private struct StudioPlaceholder: View {
  let symbol: String
  @Environment(\.colorScheme) private var scheme

  var body: some View {
    let p = PulsePalette(scheme)
    let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
    ZStack {
      shape.fill(p.mint.opacity(0.13))
        .overlay { shape.strokeBorder(p.mint.opacity(0.23)) }
        .rotationEffect(.degrees(12)).offset(x: 8, y: -3)
      shape.fill(p.field)
        .overlay { shape.fill(p.violet.opacity(0.1)) }
        .overlay { shape.strokeBorder(p.violet.opacity(0.25)) }
        .overlay {
          Image(systemName: symbol).font(.system(size: 21, weight: .medium)).foregroundStyle(p.violet)
        }
        .rotationEffect(.degrees(-7)).offset(x: -6, y: 3)
    }
    .frame(width: 51, height: 39)
    .padding(.vertical, 6)
    .accessibilityHidden(true)
  }
}

/// A committed row has no direct dependency on the recording or playback
/// clocks. Only the current phrase and live drafts need to change.
private struct StudioPhrase: View {
  let job: StudioJob
  let row: Int?
  let track: Int
  let name: String?
  let time: Int?
  let text: String
  let translation: String
  var reviewable = false
  var expanded = false
  var saving = false
  var current = false
  var located = false
  @Environment(\.colorScheme) private var theme
  private var p: PulsePalette { PulsePalette(theme) }
  private var color: Color { p.track(track) }

  var body: some View {
    HStack(alignment: .top, spacing: 12) {
      timestamp
      VStack(alignment: .leading, spacing: 4) {
        if let name {
          Text(name).font(.system(size: 12, weight: .semibold)).foregroundStyle(color)
            .lineLimit(1).truncationMode(.middle).help(name)
        }
        Text(text).font(.system(size: 15)).foregroundStyle(time == nil ? p.secondary : p.ink)
        if !translation.isEmpty {
          Text(translation).font(.system(size: 14, weight: .medium)).foregroundStyle(p.mint)
        }
      }
      .lineSpacing(2)
      .frame(maxWidth: .infinity, alignment: .leading)
      if expanded, let row, let time {
        Button { job.editVisible(at: row) } label: {
          Image(systemName: "pencil").frame(width: 28, height: 26).foregroundStyle(p.secondary)
        }.buttonStyle(StudioPress()).disabled(saving)
          .help("Исправить фразу и перевод")
          .accessibilityLabel("Исправить фразу " + StudioSnapshot.timestamp(time))
      }
    }
    .background {
      if current {
        RoundedRectangle(cornerRadius: 11).fill(color.opacity(0.09))
          .padding(-6).allowsHitTesting(false)
      }
    }
    .overlay {
      if located {
        RoundedRectangle(cornerRadius: 11).strokeBorder(color)
          .padding(-6).allowsHitTesting(false)
      }
    }
  }

  @ViewBuilder private var timestamp: some View {
    if let time {
      StudioTimecode(job: job, time: time, track: track, reviewable: reviewable, current: current)
    } else {
      Image(systemName: "ellipsis").foregroundStyle(color)
        .frame(width: 68, height: 19)
        .accessibilityLabel("Предварительный текст")
    }
  }
}

struct StudioTimecode: View {
  let job: StudioJob
  let time: Int
  let track: Int
  let reviewable: Bool
  var current = false
  @Environment(\.colorScheme) private var theme

  var body: some View {
    let p = PulsePalette(theme)
    let stamp = StudioSnapshot.timestamp(time)
    let color = p.track(track)
    Group {
      if reviewable {
        Button { job.seek(time, play: true) } label: {
          Text(stamp).frame(width: 68, height: 23)
            .foregroundStyle(current ? p.onAccent : color)
            .background(current ? color : color.opacity(0.085), in: Capsule())
        }
        .buttonStyle(StudioPress())
        .accessibilityAddTraits(current ? .isSelected : [])
        .help("Слушать с этого момента")
        .accessibilityLabel("Слушать с " + stamp)
      } else {
        Text(stamp).foregroundStyle(p.secondary).frame(width: 68, height: 19)
      }
    }
    .font(.system(size: 11, weight: .medium, design: .monospaced))
  }
}

private struct StudioSearch: View {
  @ObservedObject var job: StudioJob
  @Environment(\.colorScheme) private var scheme
  let reveal: (Int) -> Void
  @FocusState private var searching: Bool

  var body: some View {
    let p = PulsePalette(scheme)
    HStack(spacing: 13) {
      HStack(spacing: 8) {
        Button { searching = true } label: {
          Image(systemName: "magnifyingglass").foregroundStyle(p.secondary)
            .frame(width: 22, height: 26).contentShape(Rectangle())
        }
        .buttonStyle(StudioPress()).keyboardShortcut("f", modifiers: .command)
        .accessibilityLabel("Перейти к поиску").help("Перейти к поиску · ⌘F")
        let hint = "Найти в тексте и переводе"
        TextField("", text: $job.query)
          .textFieldStyle(.plain).focused($searching).disableAutocorrection(true)
          .padding(.leading, 2)
          .overlay(alignment: .leading) {
            if job.query.isEmpty {
              Text(hint).foregroundStyle(p.secondary).lineLimit(1)
                .allowsHitTesting(false).accessibilityHidden(true)
            }
          }
          .accessibilityLabel(hint)
        // Reserving the clear button keeps a long pasted query in view.
        Button {
          job.query = ""
          searching = true
        } label: {
          Image(systemName: "xmark.circle.fill").foregroundStyle(p.secondary)
            .frame(width: 22, height: 26).contentShape(Rectangle())
        }
        .buttonStyle(StudioPress()).accessibilityLabel("Очистить поиск").help("Очистить поиск")
        .opacity(job.query.isEmpty ? 0 : 1).disabled(job.query.isEmpty)
        .accessibilityHidden(job.query.isEmpty)
        Text(job.noMatchOnTrack ? "Нет фраз на дорожке" : "\(job.matches?.count ?? job.history.count) / \(job.history.count)")
          .foregroundStyle(p.secondary).monospacedDigit()
          .help("Показано фраз из всей расшифровки. Копирование и экспорт включают весь текст.")
      }
      .padding(.leading, 7).padding(.trailing, 11).frame(height: 31)
      .background(p.ink.opacity(0.055), in: Capsule())
      .overlay {
        if searching { Capsule().strokeBorder(p.accent.opacity(0.75), lineWidth: 1.5).allowsHitTesting(false) }
      }
      if job.reviewable && job.hasResult {
        Button {
          if let row = job.locate() { reveal(row) }
        } label: {
          Label("К фразе", systemImage: "scope").foregroundStyle(p.accent)
        }.buttonStyle(StudioPress()).keyboardShortcut("j", modifiers: .command)
          .disabled(job.searchPending || job.matches?.isEmpty == true)
          .help("Показать ближайшую фразу на выбранной дорожке с учётом поиска · ⌘J")
      }
      Button {
        job.editVisible(at: job.locatedRow ?? 0)
      } label: {
        Label("Правка", systemImage: "pencil").foregroundStyle(p.accent)
      }.buttonStyle(StudioPress()).keyboardShortcut("e", modifiers: .command)
        .disabled(job.saving || job.searchPending || (job.matches?.isEmpty ?? job.history.isEmpty))
        .help("Исправить текст и перевод · ⌘E")
    }
    .font(.system(size: 13))
    .padding(.horizontal, 16).frame(height: 39)
    // Wait for the native field to attach on expansion and on return
    // from the editor. An earlier focus request may be lost.
    .task {
      await Task.yield()
      if !Task.isCancelled { searching = true }
    }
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
          StudioTransportIcon(name: job.playing ? "pause.fill" : "play.fill")
            .frame(width: 30, height: 30)
            .foregroundStyle(p.onAccent)
            .background(p.accent, in: Circle())
        }.buttonStyle(StudioPress())
          .accessibilityLabel(job.playing ? "Пауза воспроизведения" : "Слушать запись")
          .help(job.playing ? "Пауза" : "Воспроизвести")
        if wide {
          Button { job.seek(max(0, job.positionMs - 5000)) } label: {
            Image(systemName: "gobackward.5").font(.system(size: 15)).frame(width: 24, height: 28)
          }.buttonStyle(StudioPress()).help("Назад на 5 секунд").accessibilityLabel("Назад на 5 секунд")
          Button {
            let end = min(job.positionMs + 5000, duration)
            job.seek(end, play: job.playing && end < duration)
          } label: {
            Image(systemName: "goforward.5").font(.system(size: 15)).frame(width: 24, height: 28)
          }.buttonStyle(StudioPress()).help("Вперёд на 5 секунд").accessibilityLabel("Вперёд на 5 секунд")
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
            HStack(spacing: 6) {
              Image(systemName: "speaker.wave.2.fill").foregroundStyle(job.solo < 0 ? p.ink : p.track(job.solo))
              Text(name).lineLimit(1).truncationMode(.middle)
              Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold))
            }
            .frame(height: 28).padding(.horizontal, 8)
            .background(p.ink.opacity(0.055), in: Capsule())
          }
          .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).frame(maxWidth: 164)
          .disabled(job.wavProgress != nil)
          .accessibilityLabel("Слушать · " + name).help("Слушать · " + name)
        }
        if job.editing == nil {
          Button(job.wavProgress.map { "Стоп \($0)%" } ?? "В WAV") { job.exportAudio() }
            .buttonStyle(PulseButton(compact: true))
            .disabled(job.saving && job.wavProgress == nil)
            .help(job.wavProgress == nil ? "Сохранить выбранный звук целиком в WAV" : "Остановить экспорт WAV")
        }
      }
      .font(.system(size: 12, weight: .medium)).monospacedDigit()
      .frame(height: wide ? 46 : 40)
      if wide {
        StudioTimeline(job: job, target: $target, expanded: true)
          .padding(.vertical, 8).padding(.horizontal, 10)
          .background(p.surface, in: RoundedRectangle(cornerRadius: 13, style: .continuous))
          .padding(.bottom, 8)
      }
    }
    .padding(.horizontal, 16)
  }
}

struct StudioCaptions: View {
  @ObservedObject var job: StudioJob
  private var paused: Bool { job.snapshot.paused }

  private var lines: (source: String, translation: String, waiting: Bool) {
    if paused { return ("Пауза", "", false) }
    if job.mutedInputs { return ("Все дорожки заглушены", "", false) }
    var source = "", target = ""
    for meter in job.snapshot.meters where !meter.draft.isEmpty {
      if !source.isEmpty { source += "  ·  " }
      source += meter.draft
      if !meter.translated.isEmpty {
        if !target.isEmpty { target += "  ·  " }
        target += meter.translated
      }
    }
    if !source.isEmpty { return (source, target, false) }
    if let cue = job.snapshot.recent.last, job.snapshot.durationMs - cue.end < 6500 {
      return (cue.original, cue.translated, false)
    }
    return (job.snapshot.loading ? "Подготовка…" : "Ожидаю речь…", "", true)
  }

  var body: some View {
    let (source, translated, waiting) = lines
    StudioCaptionPanel(job: job, paused: paused, waiting: waiting, source: source, translated: translated)
  }
}

/// Keep the window, controls and text independent of the meter refresh.
private struct StudioCaptionPanel: View {
  let job: StudioJob
  let paused: Bool
  let waiting: Bool
  let source: String
  let translated: String

  var body: some View {
    let action = paused ? "Продолжить" : "Пауза"
    HStack(spacing: 15) {
      VStack(spacing: 9) {
        // The signal is useful while waiting for speech. Once the words
        // arrive, leave the caption still and keep the mode visible.
        Group {
          if waiting { StudioLiveSignal(job: job, compact: true) }
          else { StudioLamp(color: paused || job.page == .live ? PulsePalette.sea : PulsePalette.pink) }
        }
        .frame(width: 32, height: 20)
        Button(action: job.pause) {
          StudioTransportIcon(name: paused ? "play.fill" : "pause.fill")
            .frame(width: 32, height: 32)
            .background(.white.opacity(0.15), in: Circle())
            .overlay { Circle().strokeBorder(.white.opacity(0.18)) }
        }
        .accessibilityLabel(action).help(action)
        Button(action: job.stop) {
          Image(systemName: "stop.fill").frame(width: 32, height: 32)
            .foregroundStyle(PulsePalette.plum)
            .background(PulsePalette.pink, in: Circle())
        }
        .accessibilityLabel("Остановить").help("Остановить")
      }
      StudioCaptionText(source: source, translated: translated).equatable()
      Button { job.floating = false } label: {
        Image(systemName: "xmark").font(.system(size: 13, weight: .semibold))
          .frame(width: 32, height: 32)
      }
      .accessibilityLabel("Скрыть субтитры").help("Скрыть субтитры")
      .frame(maxHeight: .infinity, alignment: .top)
    }
    .buttonStyle(StudioPress()).foregroundStyle(.white)
    .padding(.horizontal, 16).padding(.vertical, 12)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .background { StudioTransportPanel() }
    .studioGlass(24, tint: PulsePalette.plum)
    .padding(1)
  }
}

/// Truncating a two-line Text at its head leaves the first line visible
/// and cuts the middle of the sentence. Keep the most recent *words* as one
/// continuous suffix. Meter changes do not trigger another text measurement.
private struct StudioCaptionText: View, Equatable {
  let source: String
  let translated: String
  private static let original = NSFont.systemFont(ofSize: 19, weight: .medium)
  private static let target = NSFont.systemFont(ofSize: 21, weight: .semibold)
  private static let originalHeight = ceil(NSLayoutManager().defaultLineHeight(for: original))
  private static let targetHeight = ceil(NSLayoutManager().defaultLineHeight(for: target))

  var body: some View {
    GeometryReader { frame in
      let w = max(1, frame.size.width - 6)
      let lines = translated.isEmpty ? 4 : 2
      VStack(spacing: 6) {
        Text(DraftLayout.suffix(source, width: w, font: Self.original,
                                maxHeight: Self.originalHeight * CGFloat(lines)))
          .font(Font(Self.original)).lineLimit(lines).accessibilityLabel(source)
        if !translated.isEmpty {
          Text(DraftLayout.suffix(translated, width: w, font: Self.target,
                                  maxHeight: Self.targetHeight * 2))
            .font(Font(Self.target)).lineLimit(2).foregroundStyle(PulsePalette.sea)
            .accessibilityLabel(translated)
        }
      }
      .lineSpacing(1).multilineTextAlignment(.center).truncationMode(.head)
      .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
  }
}

import SwiftUI

extension PulsePalette {
  func track(_ index: Int) -> Color {
    switch index {
    case 0: return accent
    case 1: return mint
    case 2: return Color(rgb: dark ? 0xBBA6FF : 0x6347B4)
    default: return warning
    }
  }
}

/// Scrub a shared time axis. Only the final position starts decoding. The
/// waveform is a bounded summary of the source, independent of the transcript.
struct StudioTimeline: View {
  @ObservedObject var job: StudioJob
  @Binding var target: Int?
  let expanded: Bool
  @Environment(\.colorScheme) private var scheme
  @Environment(\.colorSchemeContrast) private var contrast
  @FocusState private var focused: Bool
  @State private var resume = false
  @State private var hover: CGFloat?
  private var p: PulsePalette { PulsePalette(scheme) }
  private var rows: [[UInt8]] { job.waveform }
  private var height: CGFloat { rows.count > 2 ? 25 : 32 }
  private var duration: Int { max(1, job.snapshot.durationMs) }
  private var time: Int { target ?? job.positionMs }

  var body: some View {
    HStack(alignment: .top, spacing: 10) {
      if expanded, rows.count > 1 {
        VStack(alignment: .leading, spacing: 0) {
          ForEach(rows.indices, id: \.self) { track in
            label(track)
          }
        }.frame(width: 102)
      }
      GeometryReader { frame in
        let width = max(1, frame.size.width)
        let chart = frame.size.height - (expanded ? 18 : 0)
        let x = width * CGFloat(time) / CGFloat(duration)
        ZStack(alignment: .topLeading) {
          Canvas { context, size in
            paint(&context, width: size.width, height: chart, cursor: x)
          }
          if let hover, expanded {
            let seconds = StudioSnapshot.timestamp(position(hover, width))
            Text(seconds).font(.system(size: 10, weight: .medium, design: .monospaced))
              .foregroundStyle(p.field).padding(.vertical, 2).padding(.horizontal, 5)
              .background(p.ink, in: RoundedRectangle(cornerRadius: 5))
              .position(x: min(max(34, hover), width - 34), y: chart + 9)
              .allowsHitTesting(false)
          }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .contentShape(Rectangle())
        .onContinuousHover { phase in
          switch phase {
          case .active(let point): hover = point.x
          case .ended: hover = nil
          }
        }
        .gesture(DragGesture(minimumDistance: 0).onChanged { value in
          if target == nil {
            focused = true
            resume = job.playing
            job.pausePlayback()
          }
          target = position(value.location.x, width)
        }.onEnded { value in
          let ms = position(value.location.x, width)
          job.seek(ms, play: resume && ms < duration)
          target = nil
        })
      }
      .frame(height: expanded ? height * CGFloat(rows.count) + 18 : 30)
      .focusable()
      .focused($focused)
      .focusEffectDisabled()
      .overlay {
        if focused {
          RoundedRectangle(cornerRadius: 5).stroke(p.accent, lineWidth: 1)
            .padding(-2).allowsHitTesting(false)
        }
      }
      .onKeyPress(.leftArrow) { adjust(-1000); return .handled }
      .onKeyPress(.rightArrow) { adjust(1000); return .handled }
      .onKeyPress(.space) {
        if job.playing { job.pausePlayback() } else { job.seek(time, play: true) }
        return .handled
      }
      .accessibilityElement(children: .ignore)
      .accessibilityLabel("Позиция воспроизведения")
      .accessibilityValue("\(StudioSnapshot.timestamp(time)) из \(StudioSnapshot.timestamp(duration))")
      .accessibilityHint("Стрелки перемещают на секунду. Пробел включает или останавливает звук.")
      .accessibilityAdjustableAction { adjust($0 == .increment ? 1000 : -1000) }
      .onDisappear { target = nil }
    }
  }

  private func label(_ index: Int) -> some View {
    let title = job.tracks.indices.contains(index) ? job.tracks[index].name : "Дорожка \(index + 1)"
    let selected = job.solo == index
    let audible = selected || job.solo < 0
    return Button { job.isolate(selected ? -1 : index) } label: {
      HStack(spacing: 6) {
        if selected {
          Image(systemName: "speaker.wave.2.fill").font(.system(size: 10))
        } else {
          Circle().fill(audible ? p.track(index) : p.secondary).frame(width: 7, height: 7)
        }
        Text(title == "Системный микрофон" ? "Микрофон" : title)
          .font(.system(size: 12, weight: .medium))
          .lineLimit(1).truncationMode(.tail)
      }
      .foregroundStyle(audible ? p.track(index) : p.secondary)
      .frame(maxWidth: .infinity, minHeight: height, alignment: .leading)
      .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .help(selected ? "Включить все дорожки" : "Слушать только «\(title)»")
    .accessibilityLabel(selected ? "Включить все дорожки" : "Слушать только «\(title)»")
    .disabled(job.wavProgress != nil)
  }

  private func position(_ x: CGFloat, _ width: CGFloat) -> Int {
    Int((min(1, max(0, x / width)) * CGFloat(duration)).rounded())
  }

  private func adjust(_ offset: Int) {
    let ms = min(duration, max(0, time + offset))
    job.seek(ms, play: job.playing && ms < duration)
  }

  private func paint(_ context: inout GraphicsContext, width: CGFloat, height: CGFloat, cursor: CGFloat) {
    guard width > 0, height > 0, !rows.isEmpty else { return }
    let rowHeight = height / CGFloat(rows.count)
    let columns = max(1, Int(width / (expanded ? 3.0 : 2.8)))
    let step = width / CGFloat(columns)
    let played = min(width, max(0, cursor))
    let contrastUp = contrast == .increased
    if expanded {
      for i in 0...4 {
        let x = width * CGFloat(i) / 4
        context.fill(Path(CGRect(x: x, y: 0, width: 1, height: height)), with: .color(p.secondary.opacity(0.16)))
        let value = duration * i / 4
        let stamp = StudioSnapshot.timestamp(value)
        let text = Text(duration < 3_600_000 ? String(stamp.suffix(5)) : stamp)
          .font(.system(size: 10, weight: .medium, design: .monospaced)).foregroundColor(p.secondary)
        context.draw(text, at: CGPoint(x: x, y: height + 9),
                     anchor: i == 0 ? .leading : (i == 4 ? .trailing : .center))
      }
    }
    for (index, levels) in rows.enumerated() where !levels.isEmpty {
      let center = (CGFloat(index) + 0.5) * rowHeight
      let muted = job.solo >= 0 && job.solo != index
      let color = muted ? p.secondary : p.track(index)
      var past = Path()
      var future = Path()
      for i in 0..<columns {
        let start = i * levels.count / columns
        let end = max(start + 1, (i + 1) * levels.count / columns)
        let level = CGFloat(levels[start..<end].max() ?? 0) / 255
        let h = max(1.5, (rowHeight - (expanded ? 5 : 1)) * level)
        let rect = CGRect(x: CGFloat(i) * step, y: center - h / 2, width: max(1, step - 1), height: h)
        if rect.midX <= played { past.addRoundedRect(in: rect, cornerSize: CGSize(width: 1, height: 1)) }
        else { future.addRoundedRect(in: rect, cornerSize: CGSize(width: 1, height: 1)) }
      }
      context.fill(future, with: .color(color.opacity(contrastUp ? 0.9 : (muted ? 0.37 : 0.74))))
      context.fill(past, with: .color(color.opacity(muted ? 0.55 : 1)))
    }
    if let hover {
      context.fill(Path(CGRect(x: hover, y: 0, width: 1, height: height)), with: .color(p.ink.opacity(0.55)))
    }
    let x = min(max(1, played), max(1, width - 1))
    context.fill(Path(CGRect(x: x - 1, y: 0, width: 2, height: height)), with: .color(p.ink))
    context.fill(Path(ellipseIn: CGRect(x: x - 3.5, y: -2, width: 7, height: 7)), with: .color(p.ink))
  }
}

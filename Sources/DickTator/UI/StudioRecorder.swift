import Core
import SwiftUI

struct StudioTransport: View {
  @ObservedObject var job: StudioJob
  @Environment(\.accessibilityReduceMotion) private var still
  private var paused: Bool { job.snapshot.paused }
  private var action: String {
    if job.preparingAudio { return "Отмена" }
    if job.running { return "Стоп" }
    return job.page == .record ? "Записать" : "Начать"
  }
  var body: some View {
    HStack(spacing: 18) {
      VStack(alignment: .leading, spacing: 4) {
        HStack(spacing: 7) {
          Circle().fill(job.running && !job.preparingAudio && !paused ? PulsePalette.pink : PulsePalette.sea)
            .frame(width: 7, height: 7)
          Text(job.activity).font(.system(size: 12, weight: .medium))
        }
        .lineLimit(1)
        Text(StudioSnapshot.timestamp(job.snapshot.durationMs))
          .font(.system(size: 32, weight: .semibold, design: .rounded))
          .monospacedDigit().tracking(0.25).fixedSize()
      }
      .foregroundStyle(.white)
      .frame(minWidth: 155, alignment: .leading)
      Canvas { context, size in
        let count = max(1, Int(size.width / 5))
        let step = size.width / CGFloat(count)
        let middle = size.height / 2
        let data = job.levels
        for x in 0..<count {
          let i = data.count + x - count
          let n = i >= 0 && !still ? data[i] : 0
          let height = max(3, CGFloat(n) * (size.height - 5) / 100)
          let box = CGRect(x: CGFloat(x) * step, y: middle - height / 2, width: 3, height: height)
          let color = n > 80 ? PulsePalette.pink : PulsePalette.sea
          context.fill(Path(roundedRect: box, cornerRadius: 1.5),
                       with: .color(color.opacity(n == 0 ? 0.38 : 1)))
        }
      }.frame(height: 63).accessibilityHidden(true)
      if job.running {
        Button(action: job.pause) {
          Image(systemName: paused ? "play.fill" : "pause.fill")
            .font(.system(size: 15, weight: .semibold))
            .frame(width: 40, height: 40).foregroundStyle(.white)
            .background(.white.opacity(0.15), in: Circle())
        }
        .buttonStyle(.plain)
        .disabled(!job.capturing)
        .help(paused ? "Продолжить" : "Пауза")
        .accessibilityLabel(paused ? "Продолжить" : "Пауза")
      }
      Button(action: job.running ? job.stop : job.start) {
        HStack(spacing: 7) {
          if job.stopping { ProgressView().controlSize(.small) }
          else {
            Image(systemName: job.preparingAudio ? "xmark" : job.running ? "stop.fill"
                  : (job.page == .record ? "record.circle.fill" : "captions.bubble.fill"))
              .font(.system(size: 16, weight: .medium))
          }
          Text(action)
            .font(.system(size: 14, weight: .semibold))
        }
        .frame(width: job.running ? 98 : 130, height: 41)
        .background(PulsePalette.pink, in: RoundedRectangle(cornerRadius: 11))
        .foregroundStyle(PulsePalette.plum).contentShape(Rectangle())
      }
      .buttonStyle(.plain).disabled(job.stopping || job.saving)
      .keyboardShortcut(.return, modifiers: .command)
      .help("\(action) · ⌘↩")
    }
    .padding(.horizontal, 22)
    .frame(height: 99)
    .background(
      LinearGradient(colors: [PulsePalette.plum, Color(rgb: 0x332949)], startPoint: .topLeading,
                     endPoint: .bottomTrailing),
      in: RoundedRectangle(cornerRadius: 16, style: .continuous))
  }
}

struct StudioMixer: View {
  @ObservedObject var job: StudioJob
  @Environment(\.colorScheme) private var scheme
  private var p: PulsePalette { PulsePalette(scheme) }
  private var locked: Bool { job.running || job.saving }

  var body: some View {
    VStack(alignment: .leading, spacing: 10) {
      HStack(spacing: 15) {
        Text("Источники").font(.system(size: 16, weight: .semibold)).foregroundStyle(p.ink)
        Spacer()
        if job.running {
          Text("Уровень записи").font(.caption).foregroundStyle(p.secondary)
        } else {
          Button(action: job.refresh) {
            Label("Обновить", systemImage: "arrow.clockwise")
          }.help("Включи звук в нужном приложении и обнови список.").disabled(locked)
          if job.lanes.count < 3 && job.mayChooseApp {
            Button {
              job.lanes.append(.init(microphone: false, source: nil, language: .english))
              job.refresh()
            } label: {
              Label("Ещё приложение", systemImage: "plus")
            }.disabled(locked)
          }
        }
      }
      .buttonStyle(.plain).foregroundStyle(p.accent)
      VStack(spacing: 0) {
        ForEach(Array(job.lanes.enumerated()), id: \.element.id) { index, lane in
          if index > 0 { Divider().padding(.leading, 50) }
          source(lane, at: index)
        }
      }
      .padding(.vertical, 3).modifier(StudioCard())
      HStack(spacing: 23) {
        Toggle("Перевод RU ⇄ EN", isOn: $job.translate)
          .disabled(locked).help("Для каждой дорожки используется второй язык пары.")
        Toggle("Поверх окон", isOn: $job.floating)
          .help("Показывать субтитры в плавающем окне")
        Spacer(minLength: 4)
        if !OutputProcess.supported {
          Text("Для звука приложений нужна macOS 14.2+").foregroundStyle(p.warning).font(.caption)
        } else if job.lanes.contains(where: { $0.source == .system }) {
          Text("Весь системный звук").foregroundStyle(p.warning).font(.caption)
        }
      }
      .toggleStyle(.switch).controlSize(.small).font(.system(size: 13, weight: .medium))
      .padding(.top, 1)
    }
  }

  private func source(_ lane: StudioLane, at i: Int) -> some View {
    let level = lane.muted ? 0 : (job.meter(lane)?.level ?? 0)
    let muted = lane.source == nil
    return HStack(spacing: 14) {
      Image(systemName: lane.microphone ? "mic.fill" : (lane.source == .system
                        ? "speaker.wave.2.fill" : "macwindow"))
        .font(.system(size: 15, weight: .medium)).frame(width: 22)
        .foregroundStyle(muted ? p.secondary : p.accent)
        .accessibilityLabel(lane.microphone ? "Микрофон" : "Звук приложения")
      if locked {
        Text(lane.title(job.mics)).lineLimit(1).truncationMode(.middle)
          .frame(maxWidth: .infinity, alignment: .leading)
          .font(.system(size: 14, weight: .medium)).foregroundStyle(muted ? p.secondary : p.ink)
      } else {
        Menu {
          if lane.microphone {
            choice("Выключить микрофон", nil, lane, i)
            Divider()
            choice("Системный микрофон", .microphone(""), lane, i)
            ForEach(job.mics, id: \.uid) { mic in
              choice(mic.name, .microphone(mic.uid), lane, i)
            }
          } else {
            choice("Отключить", nil, lane, i)
            Divider()
            if job.processes.isEmpty { Text("Включи звук в приложении") }
            ForEach(job.processes) { app in
              choice(app.title, .application(app), lane, i)
                .disabled(job.lanes.contains { $0.id != lane.id && $0.source == .application(app) })
            }
            Button("Обновить список", action: job.refresh)
            Divider()
            choice("Весь звук Mac", .system, lane, i)
          }
        } label: {
          HStack {
            Text(lane.title(job.mics)).lineLimit(1).truncationMode(.middle)
              .font(.system(size: 14, weight: .medium)).foregroundStyle(muted ? p.secondary : p.ink)
            Spacer(minLength: 1)
            Image(systemName: "chevron.up.chevron.down").font(.system(size: 11, weight: .semibold))
              .foregroundStyle(p.secondary)
          }
          .frame(height: 32).contentShape(Rectangle())
        }
        .menuStyle(.borderlessButton).menuIndicator(.hidden)
        .disabled(locked || (!lane.microphone && !OutputProcess.supported))
        .help(lane.title(job.mics))
          .frame(maxWidth: .infinity, alignment: .leading)
          .tint(muted ? p.secondary : p.ink)
      }
      if job.running {
        HStack(spacing: 3) {
          ForEach(0..<16) { j in
            Capsule().fill(level > j * 6 ? (j < 13 ? p.mint : p.accent) : p.border)
              .frame(width: 4, height: 14)
          }
        }
        .frame(width: 116)
        .accessibilityElement(children: .ignore).accessibilityLabel("Уровень сигнала")
        .accessibilityValue("\(level)%")
      } else if !muted {
        mixerControls(lane, at: i)
      } else {
        Spacer().frame(width: 102)
      }
      if locked {
        Text(muted ? "—" : lane.language.rawValue.uppercased())
          .font(.system(size: 12, weight: .semibold))
          .foregroundStyle(p.secondary)
          .frame(width: 40, height: 24)
          .background(p.rail, in: RoundedRectangle(cornerRadius: 6))
      } else if muted {
        Spacer().frame(width: 80)
      } else {
        StudioLanguage(language: $job.lanes[i].language)
      }
      if job.running {
        if muted { Spacer().frame(width: 102) }
        else { mixerControls(lane, at: i) }
      } else {
        Button {
          if i >= 2 { job.lanes.remove(at: i) }
          else if lane.microphone {
            job.setSource(muted ? .microphone("") : nil, index: i)
          } else { job.setSource(nil, index: i) }
        } label: {
          Image(systemName: lane.microphone ? (muted ? "mic.slash.fill" : "power") :
              (i >= 2 ? "minus.circle" : "xmark.circle"))
            .font(.system(size: 14, weight: .medium))
            .foregroundStyle(muted && i < 2 ? p.secondary : p.accent)
            .frame(width: 22, height: 28)
        }
        .buttonStyle(.plain).disabled(locked || (i == 1 && muted))
        .opacity(locked || (i == 1 && muted) ? 0 : 1)
        .accessibilityLabel(muted && lane.microphone ? "Включить микрофон" : "Отключить источник")
        .help(muted && lane.microphone ? "Включить микрофон" : "Отключить источник")
      }
    }.padding(.horizontal, 15).frame(height: 48)
  }

  private func mixerControls(_ lane: StudioLane, at i: Int) -> some View {
    let toggle = lane.muted ? "Вернуть звук дорожки" : "Заглушить дорожку"
    return HStack(spacing: 10) {
      Menu {
        ForEach([25, 50, 75, 100, 125, 150, 200], id: \.self) { percent in
          Button { job.mix(index: i, percent: UInt16(percent), muted: lane.muted) } label: {
            if lane.percent == percent { Label("\(percent)%", systemImage: "checkmark") }
            else { Text("\(percent)%") }
          }
        }
      } label: {
        Text("\(lane.percent)%").font(.system(size: 12, weight: .semibold)).monospacedDigit()
      }
      .menuStyle(.borderlessButton).frame(width: 63)
      .accessibilityLabel("Уровень записи · " + lane.title(job.mics))
      .help("Уровень для записи и распознавания. Громкость устройства не изменится.")
      Button {
        job.mix(index: i, percent: lane.percent, muted: !lane.muted)
      } label: {
        Image(systemName: lane.muted ? "speaker.slash.fill" : "speaker.wave.2.fill")
          .foregroundStyle(lane.muted ? p.accent : p.mint)
          .frame(width: 29, height: 27)
          .background(p.rail, in: RoundedRectangle(cornerRadius: 7))
      }
      .buttonStyle(.plain)
      .accessibilityLabel(toggle + " · " + lane.title(job.mics))
      .help(toggle + ". Источник останется подключён.")
    }.disabled(locked && !job.capturing)
  }

  private func choice(_ name: String, _ source: StudioSource?, _ lane: StudioLane, _ i: Int)
    -> some View
  {
    Button { job.setSource(source, index: i) } label: {
      if lane.source == source { Label(name, systemImage: "checkmark") } else { Text(name) }
    }
  }
}

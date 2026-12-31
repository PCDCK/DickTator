import SwiftUI

/// The original session remains playable until the user saves a separate version.
struct StudioEditor: View {
  @ObservedObject var job: StudioJob
  let index: Int
  // SwiftUI may still render this view as a lock or clear removes the session.
  let cue: StudioSnapshot.Cue
  let track: StudioTrack
  @State private var discarding = false
  @Environment(\.colorScheme) private var scheme
  private var p: PulsePalette { PulsePalette(scheme) }

  var body: some View {
    let start = StudioSnapshot.timestamp(cue.start)
    let code = track.language.uppercased()
    VStack(alignment: .leading, spacing: 0) {
      HStack(spacing: 14) {
        Text("Правка фраз").font(.system(size: 15, weight: .semibold))
        if !job.corrections.isEmpty {
          Text("Изменено · \(job.corrections.count)").foregroundStyle(p.accent)
        }
        Spacer()
        arrow(index - 1, previous: true)
        Text("\(index + 1) / \(job.history.count)").monospacedDigit()
        arrow(index + 1, previous: false)
      }
      .padding(.horizontal, 17).frame(height: 48)
      Divider()
      if job.reviewable {
        StudioReview(job: job)
        Divider()
      }
      VStack(alignment: .leading, spacing: 10) {
        HStack(spacing: 12) {
          if job.reviewable {
            Button(start) { job.seek(cue.start, play: true) }
              .buttonStyle(.plain).foregroundStyle(p.accent).monospacedDigit()
              .help("Прослушать с начала фразы")
          } else { Text(start).foregroundStyle(p.secondary).monospacedDigit() }
          Text(track.name).lineLimit(1).truncationMode(.middle)
          Spacer()
          Button("Вернуть исходный текст", action: job.resetPhrase)
            .buttonStyle(.plain).foregroundStyle(p.secondary)
            .disabled(job.translationProgress != nil || job.corrections[index] == nil)
        }
        field("Оригинал · " + code, key: \.original)
        field("Перевод · " + (code == "RU" ? "EN" : "RU"), key: \.translated)
        Text(job.recordingProject
             ? "Копия появится рядом с записью. Исходный проект и WAV сохранятся."
             : "Выбери папку для копии с текстом и субтитрами. Звук в копию не входит.")
          .font(.system(size: 12)).foregroundStyle(p.secondary)
          .fixedSize(horizontal: false, vertical: true)
      }
      .padding(17)
      Divider()
      HStack(spacing: 12) {
        Spacer()
        Button("Отмена") {
          if job.translationProgress != nil { job.translateGaps() }
          else if job.corrections.isEmpty { job.endEditing() }
          else { discarding = true }
        }
        .buttonStyle(PulseButton()).keyboardShortcut(.cancelAction)
          .help(job.translationProgress == nil ? "Выйти из редактора" : "Остановить перевод")
        Button(job.saving ? "Сохраняю…" : "Сохранить копию", action: job.saveCorrections)
          .buttonStyle(PulseButton(primary: true)).keyboardShortcut("s", modifiers: .command)
          .disabled(job.translationProgress != nil || job.corrections.isEmpty)
      }
      .frame(height: 62).padding(.horizontal, 16)
    }
    .font(.system(size: 13, weight: .medium))
    .foregroundStyle(p.ink)
    .modifier(StudioCard())
    .disabled(job.saving)
    .alert("Отменить все правки?", isPresented: $discarding) {
      Button("Продолжить правку", role: .cancel) {}
      Button("Отменить правки", role: .destructive, action: job.endEditing)
    }
  }

  private func arrow(_ destination: Int, previous: Bool) -> some View {
    Button { job.edit(at: destination) } label: {
      Image(systemName: previous ? "chevron.left" : "chevron.right")
        .frame(width: 28, height: 25)
        .background(p.surface, in: RoundedRectangle(cornerRadius: 7))
    }
    .buttonStyle(.plain)
    .keyboardShortcut(previous ? "[" : "]", modifiers: .command)
    .disabled(job.translationProgress != nil || !job.history.indices.contains(destination))
    .accessibilityLabel(previous ? "Предыдущая фраза" : "Следующая фраза")
  }

  private func field(_ title: String, key: WritableKeyPath<StudioCorrection, String>) -> some View {
    let text = Binding(
      get: { job.draft?[keyPath: key] ?? "" },
      set: { job.update(key, value: $0) })
    return VStack(alignment: .leading, spacing: 6) {
      HStack {
        Text(title).foregroundStyle(key == \.original ? p.secondary : p.mint)
        if key == \.translated {
          Spacer()
          Button(job.translationProgress ?? "Перевести пустые поля", action: job.translateGaps)
            .buttonStyle(.plain).foregroundStyle(p.accent).monospacedDigit()
            .help(job.translationProgress != nil ? "Остановить перевод без изменений"
                  : "Перевести все фразы без перевода. Заполненные поля сохранятся.")
        }
      }
      TextEditor(text: text)
        .font(.system(size: 15)).scrollContentBackground(.hidden)
        .frame(minHeight: 40, maxHeight: .infinity)
        .padding(.horizontal, 8).padding(.vertical, 9)
        .background(p.surface, in: RoundedRectangle(cornerRadius: 9))
        .overlay { RoundedRectangle(cornerRadius: 9).strokeBorder(p.border) }
        .accessibilityLabel(title)
        .disabled(job.translationProgress != nil)
        .id(index)
    }
  }
}

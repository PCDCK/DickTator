import SwiftUI

/// The original session remains playable until the user saves a separate version.
struct StudioEditor: View {
  @ObservedObject var job: StudioJob
  let index: Int
  // SwiftUI may still render this view as a lock or clear removes the session.
  let cue: StudioSnapshot.Cue
  let track: StudioTrack
  @State private var discarding = false
  @FocusState private var focus: Field?
  @State private var lastField: Field = .original
  @Environment(\.colorScheme) private var scheme
  private var p: PulsePalette { PulsePalette(scheme) }
  private enum Field { case original, translation }

  var body: some View {
    let code = track.language.uppercased()
    VStack(alignment: .leading, spacing: 0) {
      HStack(spacing: 12) {
        Text("Правка фраз").font(.system(size: 15, weight: .semibold))
        if !job.corrections.isEmpty {
          Text("Изменено · \(job.corrections.count)")
            .foregroundStyle(p.accent).font(.system(size: 12, weight: .medium))
            .padding(.horizontal, 9).frame(height: 24)
            .background(p.accent.opacity(0.09), in: Capsule())
        }
        Spacer()
        arrow(index - 1, previous: true)
        Text("\(index + 1) / \(job.history.count)").monospacedDigit()
        arrow(index + 1, previous: false)
      }
      .padding(.horizontal, 17).frame(height: 48)
      if job.reviewable { StudioReview(job: job) }

      VStack(alignment: .leading, spacing: 12) {
        HStack(spacing: 10) {
          StudioTimecode(job: job, time: cue.start, track: cue.track, reviewable: job.reviewable)
          Text(track.name).lineLimit(1).truncationMode(.middle)
            .foregroundStyle(p.track(cue.track)).help(track.name)
          Spacer(minLength: 1)
          if job.corrections[index] != nil {
            Button(action: job.resetPhrase) {
              Label("Сбросить правки", systemImage: "arrow.uturn.backward")
                .foregroundStyle(p.secondary)
            }
            .buttonStyle(StudioPress()).disabled(job.translationProgress != nil)
            .help("Вернуть исходный текст и перевод этой фразы")
          }
        }.frame(height: 24)
        field("Оригинал · " + code, key: \.original)
        field("Перевод · " + (code == "RU" ? "EN" : "RU"), key: \.translated)
      }
      .padding(.horizontal, 17).padding(.top, 8)
      HStack(spacing: 12) {
        Text(job.recordingProject
             ? "Копия появится рядом с записью. Оригинал и WAV сохранятся."
             : "В копию войдут текст и субтитры без звука.")
          .font(.system(size: 12)).foregroundStyle(p.secondary)
          .fixedSize(horizontal: false, vertical: true)
        Spacer(minLength: 0)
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
          .help("Сохранить копию · ⌘S")
      }
      .frame(height: 63).padding(.horizontal, 17)
    }
    .font(.system(size: 13, weight: .medium))
    .foregroundStyle(p.ink)
    .modifier(StudioCard())
    .disabled(job.saving)
    // Each phrase has its own editor and undo history. Restore focus once
    // the previous NSTextView has released it, including after ⌘[ and ⌘].
    .task(id: index) {
      focus = nil
      await Task.yield()
      if !Task.isCancelled { focus = lastField }
    }
    .onChange(of: focus) { if let focus { lastField = focus } }
    .alert("Отменить все правки?", isPresented: $discarding) {
      Button("Продолжить правку", role: .cancel) {}
      Button("Отменить правки", role: .destructive, action: job.endEditing)
    }
  }

  private func arrow(_ destination: Int, previous: Bool) -> some View {
    let action = previous ? "Предыдущая фраза" : "Следующая фраза"
    return Button { job.edit(at: destination) } label: {
      Image(systemName: previous ? "chevron.left" : "chevron.right")
        .frame(width: 28, height: 28)
        .background(p.ink.opacity(0.06), in: Circle())
    }
    .buttonStyle(StudioPress())
    .keyboardShortcut(previous ? "[" : "]", modifiers: .command)
    .disabled(job.translationProgress != nil || !job.history.indices.contains(destination))
    .accessibilityLabel(action).help(action + (previous ? " · ⌘[" : " · ⌘]"))
  }

  private func field(_ title: String, key: WritableKeyPath<StudioCorrection, String>) -> some View {
    let text = Binding(
      get: { job.draft?[keyPath: key] ?? "" },
      set: { job.update(key, value: $0) })
    let field: Field = key == \.original ? .original : .translation
    let tint = field == .original ? p.accent : p.mint
    let shape = RoundedRectangle(cornerRadius: 13, style: .continuous)
    return VStack(alignment: .leading, spacing: 7) {
      HStack {
        Text(title).foregroundStyle(field == .original ? p.ink : p.mint)
        if field == .translation {
          Spacer()
          Button(job.translationProgress ?? "Перевести пустые поля", action: job.translateGaps)
            .buttonStyle(StudioPress()).foregroundStyle(p.accent).monospacedDigit()
            .help(job.translationProgress != nil ? "Остановить перевод без изменений"
                  : "Перевести все фразы без перевода. Заполненные поля сохранятся.")
        }
      }
      Group {
        if #available(macOS 15.0, *) { StudioEditArea(text: text) }
        else { TextEditor(text: text) }
      }
        .font(.system(size: 15)).lineSpacing(3).scrollContentBackground(.hidden)
        .focused($focus, equals: field)
        .frame(minHeight: 40, maxHeight: .infinity)
        .padding(.horizontal, 8).padding(.vertical, 10)
        .background(p.ink.opacity(0.045), in: shape)
        .overlay {
          shape.strokeBorder(focus == field ? tint : p.border, lineWidth: focus == field ? 1.5 : 1)
            .allowsHitTesting(false)
        }
        .accessibilityLabel(title)
        .disabled(job.translationProgress != nil)
        .id(index)
    }
  }
}

// A newly bound native editor can put the caret at the end while still
// showing the first line. Start each phrase at its first visible character.
@available(macOS 15.0, *)
private struct StudioEditArea: View {
  @Binding var text: String
  @State private var selection: TextSelection?

  var body: some View {
    TextEditor(text: $text, selection: $selection)
      .onAppear { selection = TextSelection(insertionPoint: text.startIndex) }
  }
}

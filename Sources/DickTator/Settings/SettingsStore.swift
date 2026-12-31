import Combine
import Core
import Foundation

/// The menu and the setup window edit the same live preferences.
final class SettingsStore: ObservableObject {
  private let prefs: UserDefaults
  var shortcutChanged: () -> Void = {}

  @Published var shortcut: Shortcut {
    didSet {
      guard shortcut != oldValue else { return }
      prefs.set(shortcut.rawValue, forKey: "shortcut")
      shortcutChanged()
    }
  }
  @Published var language: Language {
    didSet { prefs.set(language.rawValue, forKey: "language") }
  }
  @Published var device: String {
    didSet { prefs.set(device, forKey: "device") }
  }
  @Published var automaticInsertion: Bool {
    didSet { prefs.set(!automaticInsertion, forKey: "manualCopy") }
  }
  var configured: Bool {
    get { prefs.bool(forKey: "configured") }
    set { prefs.set(newValue, forKey: "configured") }
  }

  init(_ prefs: UserDefaults = .standard) {
    self.prefs = prefs
    shortcut = Shortcut(rawValue: prefs.string(forKey: "shortcut") ?? "") ?? .rightOption
    language = Language(rawValue: prefs.string(forKey: "language") ?? "") ?? .automatic
    device = prefs.string(forKey: "device") ?? ""
    automaticInsertion = !prefs.bool(forKey: "manualCopy")
  }
}

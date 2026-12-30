import Core
import Foundation

final class SettingsStore {
  private let prefs = UserDefaults.standard
  var shortcut: Shortcut {
    get { Shortcut(rawValue: prefs.string(forKey: "shortcut") ?? "") ?? .rightOption }
    set { prefs.set(newValue.rawValue, forKey: "shortcut") }
  }
  var language: Language {
    get { Language(rawValue: prefs.string(forKey: "language") ?? "") ?? .russian }
    set { prefs.set(newValue.rawValue, forKey: "language") }
  }
  var device: String {
    get { prefs.string(forKey: "device") ?? "" }
    set { prefs.set(newValue, forKey: "device") }
  }
  var configured: Bool {
    get { prefs.bool(forKey: "configured") }
    set { prefs.set(newValue, forKey: "configured") }
  }
}

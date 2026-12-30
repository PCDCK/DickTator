import AppKit
import Core

@main
struct CheckHotkeys {
  static func main() {
    let app = NSApplication.shared
    app.setActivationPolicy(.prohibited)
    let manager = HotkeyManager(SettingsStore())
    var actions = [KeyGesture.Action]()
    var acceptStart = true
    manager.onAction = { action in
      actions.append(action)
      return action != .start || acceptStart
    }
    manager.install()
    defer { manager.uninstall() }
    let right = NSEvent.ModifierFlags.option.union(.init(rawValue: 0x40))
    let left = NSEvent.ModifierFlags.option.union(.init(rawValue: 0x20))
    func send(_ flags: NSEvent.ModifierFlags, key: UInt16 = 61, escape: Bool = false) {
      let event = NSEvent.keyEvent(
        with: escape ? .keyDown : .flagsChanged, location: .zero,
        modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: 0,
        context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false,
        keyCode: key)!
      // Local dispatch only. Never post events to a different process.
      app.sendEvent(event)
    }
    send(left, key: 58)
    send([], key: 58)
    send(right)
    send(right)
    send([])
    send(right)
    send(right, key: 53, escape: true)
    send([])
    send(right)
    send(right.union(.command), key: 55)
    send(right, key: 55)
    send([])
    guard actions == [.start, .finish, .start, .cancel, .start, .cancel] else { exit(1) }
    print("Local AppKit", actions)
    actions.removeAll()
    acceptStart = false
    send(right)
    send(right, key: 53, escape: true)
    send([])
    acceptStart = true
    send(right)
    send([])
    guard actions == [.start, .start, .finish] else { exit(1) }
    print("Refused gesture released without cancellation")
  }
}

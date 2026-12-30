import AVFoundation
import AppKit
import ApplicationServices

enum PermissionManager {
  static var microphone: Bool { AVCaptureDevice.authorizationStatus(for: .audio) == .authorized }
  static var accessibility: Bool { AXIsProcessTrusted() }
  static var ready: Bool { microphone && accessibility }
  static func requestMic() {
    if AVCaptureDevice.authorizationStatus(for: .audio) == .notDetermined {
      AVCaptureDevice.requestAccess(for: .audio) { _ in }
    } else {
      open("Microphone")
    }
  }
  static func requestAccessibility() {
    let options = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true]
    _ = AXIsProcessTrustedWithOptions(options as CFDictionary)
    open("Accessibility")
  }
  private static func open(_ pane: String) {
    if let url = URL(
      string: "x-apple.systempreferences:com.apple.preference.security?Privacy_" + pane)
    {
      NSWorkspace.shared.open(url)
    }
  }
}

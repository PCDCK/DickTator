import AppKit
import CoreAudio

// Disposable GitHub-hosted VM only. Launch only this run's verified bundle,
// never inspect window titles or screen contents and never request input access.
@main struct Check {
  @MainActor static func wait(_ reason: String, timeout: Double = 24, _ check: () -> Bool) {
    let end = Date().addingTimeInterval(timeout)
    while !check() {
      precondition(Date() < end, reason)
      RunLoop.current.run(until: Date().addingTimeInterval(0.04))
    }
  }

  @MainActor static func run(_ url: URL, file: URL? = nil) -> NSRunningApplication {
    let configuration = NSWorkspace.OpenConfiguration()
    configuration.addsToRecentItems = false
    configuration.createsNewApplicationInstance = false
    configuration.activates = true
    var app: NSRunningApplication?
    let clock = ProcessInfo.processInfo.systemUptime
    let callback: @Sendable (NSRunningApplication?, Error?) -> Void = { launched, error in
      guard let launched else { fatalError(error?.localizedDescription ?? "Cannot launch app") }
      DispatchQueue.main.async { app = launched }
    }
    if let file {
      NSWorkspace.shared.open([file], withApplicationAt: url, configuration: configuration, completionHandler: callback)
    } else {
      NSWorkspace.shared.openApplication(at: url, configuration: configuration, completionHandler: callback)
    }
    wait("LaunchServices timeout") { app != nil }
    let active = app!
    precondition(active.bundleURL?.resolvingSymlinksInPath().path == url.resolvingSymlinksInPath().path)
    let pid = active.processIdentifier
    wait(file == nil ? "Compact dictation missing" : "Studio window missing") {
      precondition(!active.isTerminated, "App exited")
      let info = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
      for window in (info as? [[String:Any]]) ?? [] {
        guard window[kCGWindowOwnerPID as String] as? Int32 == pid,
              window[kCGWindowLayer as String] as? Int == 0,
              let rect = window[kCGWindowBounds as String] as? [String:Any],
              let width = rect["Width"] as? Int, let height = rect["Height"] as? Int,
              width > 0, height > 0 else { continue }
        let compact = (495...540).contains(width) && (400...800).contains(height)
        let studio = width >= 850 && height >= 630
        if file == nil { precondition(!studio, "Studio unexpectedly open on ordinary launch") }
        guard file == nil ? compact : studio else { continue }
        let elapsed = Int((ProcessInfo.processInfo.systemUptime-clock)*1000)
        let label = compact ? "Compact dictation" : "Studio"
        print("\(label) window · \(width) x \(height) · \(elapsed) ms")
        return true
      }
      return false
    }
    RunLoop.current.run(until: Date().addingTimeInterval(1.6))
    precondition(!active.isTerminated)
    return active
  }

  @MainActor static func close(_ app: NSRunningApplication) {
    precondition(app.terminate())
    wait("Clean shutdown timeout") { app.isTerminated }
    RunLoop.current.run(until: Date().addingTimeInterval(0.5))
  }

  @MainActor static func main() throws {
    print(ProcessInfo.processInfo.operatingSystemVersionString)
    let env = ProcessInfo.processInfo.environment
    precondition(env["GITHUB_ACTIONS"] == "true" && env["GITHUB_REPOSITORY"] == "PCDCK/DickTator")
    let target = URL(fileURLWithPath: CommandLine.arguments[1])
    precondition(target.lastPathComponent == "DickTator.app" && target.path.hasPrefix(env["RUNNER_TEMP"]! + "/"))
    let file = target.deletingLastPathComponent().appendingPathComponent("Проект с пробелами.dicktator")
    let sample = """
    {"version":2,"audio":false,"duration_ms":2800,"tracks":[{"name":"Test","language":"auto"}],
    "cues":[{"track":0,"language":"ru","start":70,"end":1200,"original":"Привет","translated":"Hello"},
             {"track":0,"language":"en","start":1250,"end":2500,"original":"Good morning","translated":"Доброе утро"}]}
    """
    try sample.write(to: file, atomically:true, encoding:.utf8)
    let id = "ru.elaylama.DickTator"
    precondition(NSRunningApplication.runningApplications(withBundleIdentifier: id).isEmpty)
    let first = run(target)
    precondition(first.activationPolicy == .accessory)
    let second = run(target, file:file)
    precondition(first.processIdentifier == second.processIdentifier)
    precondition(NSRunningApplication.runningApplications(withBundleIdentifier:id).count == 1)
    close(first)
    print("Normal launch and project handoff to same menu bar app OK")
    let third = run(target, file:file)
    close(third)
    let after = try String(contentsOf:file, encoding:.utf8)
    precondition(after == sample)
    print("Cold project launch, unmodified source and normal exit OK")
    var device = AudioObjectID(kAudioObjectUnknown)
    var property = AudioObjectPropertyAddress(mSelector:kAudioHardwarePropertyDefaultOutputDevice,
      mScope:kAudioObjectPropertyScopeGlobal, mElement:kAudioObjectPropertyElementMain)
    var size = UInt32(MemoryLayout.size(ofValue:device))
    let status = AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &property, 0, nil, &size, &device)
    if status == noErr && device != kAudioObjectUnknown {
      try "available".write(toFile:"qa-output-device", atomically:true, encoding:.utf8)
      print("Default output available on the GitHub VM")
    } else {
      print("No default audio output on the GitHub VM")
    }
  }
}

import AppKit
import ApplicationServices
import Core

// Explicit opt-in integration test. Only touch an editor with the fresh random test marker.
@main
struct CheckInsertion {
  static func value(_ node: AXUIElement, _ key: String) -> CFTypeRef? {
    var result: CFTypeRef?
    guard AXUIElementCopyAttributeValue(node, key as CFString, &result) == .success else {
      return nil
    }
    return result
  }
  static func wait(_ duration: Double) {
    RunLoop.main.run(until: Date().addingTimeInterval(duration))
  }
  static func range(_ field: AXUIElement) -> CFRange? {
    guard let selected = value(field, kAXSelectedTextRangeAttribute),
      CFGetTypeID(selected) == AXValueGetTypeID()
    else { return nil }
    var r = CFRange()
    guard AXValueGetValue(selected as! AXValue, .cfRange, &r) else { return nil }
    return r
  }
  static func focusTestArea(_ node: AXUIElement, _ mark: String, depth: Int = 0) -> Bool {
    guard depth < 24 else { return false }
    if value(node, kAXRoleAttribute) as? String == "AXTextArea",
      value(node, kAXValueAttribute) as? String == mark
    {
      return AXUIElementSetAttributeValue(node, kAXFocusedAttribute as CFString, kCFBooleanTrue)
        == .success
    }
    let children = (value(node, kAXChildrenAttribute) as? [AXUIElement]) ?? []
    return children.contains { focusTestArea($0, mark, depth: depth + 1) }
  }
  static func main() throws {
    guard AXIsProcessTrusted(), CommandLine.arguments.count == 4,
      let repeats = Int(CommandLine.arguments[3]), (1...20).contains(repeats)
    else { exit(2) }
    let appID = CommandLine.arguments[1]
    let mark = CommandLine.arguments[2]
    guard ["com.apple.TextEdit", "com.google.Chrome", "com.apple.Safari"].contains(appID),
      UUID(uuidString: mark) != nil
    else { exit(2) }
    NSApplication.shared.setActivationPolicy(.prohibited)
    var stage = "frontmost"
    for attempt in 0..<45 {
      wait(0.1)
      guard let process = NSWorkspace.shared.frontmostApplication, process.bundleIdentifier == appID
      else { continue }
      stage = "window"
      let app = AXUIElementCreateApplication(process.processIdentifier)
      guard let w = value(app, kAXFocusedWindowAttribute),
        let title = value(w as! AXUIElement, kAXTitleAttribute) as? String,
        title.contains(mark)
      else { continue }
      if attempt % 12 == 2 && appID != "com.apple.TextEdit" {
        print(appID, "focus", focusTestArea(w as! AXUIElement, mark))
        continue
      }
      stage = "focus"
      guard
        let f = value(app, kAXFocusedUIElementAttribute)
          ?? value(AXUIElementCreateSystemWide(), kAXFocusedUIElementAttribute)
      else { continue }
      stage = "marker"
      let field = f as! AXUIElement
      var owner: pid_t = -1
      guard AXUIElementGetPid(field, &owner) == .success, owner == process.processIdentifier else {
        continue
      }
      guard
        (value(field, kAXValueAttribute) as? String)?.trimmingCharacters(
          in: .whitespacesAndNewlines) == mark
      else { continue }
      var previous = mark
      var observedTimes = [Double]()
      var completedTimes = [Double]()
      func stillInTestField() -> Bool {
        guard NSWorkspace.shared.frontmostApplication?.processIdentifier == owner,
          value(app, kAXFocusedWindowAttribute).map({ CFEqual($0, w) }) == true,
          (value(w as! AXUIElement, kAXTitleAttribute) as? String)?.contains(mark) == true,
          let current = value(app, kAXFocusedUIElementAttribute)
            ?? value(AXUIElementCreateSystemWide(), kAXFocusedUIElementAttribute)
        else { return false }
        return CFEqual(current, field)
      }
      for iteration in 0..<repeats {
        func refuse(_ reason: String) -> Never {
          print(appID, "trial", iteration + 1, "stopped:", reason)
          exit(1)
        }
        guard stillInTestField(), value(field, kAXValueAttribute) as? String == previous
        else { refuse("test document or field changed") }
        var selection = CFRange(location: 0, length: previous.utf16.count)
        guard let axRange = AXValueCreate(.cfRange, &selection),
          AXUIElementSetAttributeValue(field, kAXSelectedTextRangeAttribute as CFString, axRange)
            == .success
            || value(field, kAXSelectedTextAttribute) as? String == previous
        else {
          print(appID, "no selection")
          exit(1)
        }
        // Setting the synthetic selection is asynchronous in some web views. Only wait
        // for its acknowledgement *before* capturing the target. Never retry a paste.
        let deadline = ProcessInfo.processInfo.systemUptime + 0.6
        while true {
          wait(0.02)
          guard stillInTestField() else { refuse("focus changed while selecting") }
          if let r = range(field), r.location == 0, r.length == previous.utf16.count,
            value(field, kAXSelectedTextAttribute) as? String == previous
          {
            break
          }
          if ProcessInfo.processInfo.systemUptime >= deadline {
            refuse("editor did not confirm the requested test selection")
          }
        }
        let capture = ProcessInfo.processInfo.systemUptime
        guard let target = FocusedTarget.capture() else { refuse("capture unavailable") }
        guard target.pid == owner, stillInTestField() else { refuse("focus changed at capture") }
        guard target.valid() else { refuse("captured target no longer valid") }
        guard value(field, kAXSelectedTextAttribute) as? String == previous
        else { refuse("selection changed during capture") }
        let captured = (ProcessInfo.processInfo.systemUptime - capture) * 1000
        // Include a run-loop turn between target capture and insertion, as in a real utterance.
        wait(iteration == 0 ? 0.65 : 0.10)
        guard stillInTestField(), target.valid(),
          value(field, kAXSelectedTextAttribute) as? String == previous
        else { refuse("field, selection or focus changed during pause") }
        let expected = iteration.isMultiple(of: 2) ? "Привет, Mac!" : "Hello from DickTator."
        let typesBefore = Set(NSPasteboard.general.types ?? [])
        let initialLength = value(field, kAXNumberOfCharactersAttribute) as? Int
        let service = TextInsertionService()
        var result: TextInsertionService.Result?
        let start = ProcessInfo.processInfo.systemUptime
        func elapsed() -> Double { (ProcessInfo.processInfo.systemUptime - start) * 1000 }
        var ended: Double?
        var observed: Double?
        service.insert(expected, target: target) {
          result = $0
          ended = elapsed()
        }
        let dispatched = elapsed()
        // Only read the disposable marker field, never an editor fetched after posting Cmd+V.
        for _ in 0..<100 {
          if observed == nil, value(field, kAXValueAttribute) as? String == expected {
            observed = elapsed()
          }
          if result != nil && observed != nil { break }
          wait(0.01)
        }
        wait(0.15)
        let correct = value(field, kAXValueAttribute) as? String == expected
        let caret = range(field)
        let length = value(field, kAXNumberOfCharactersAttribute) as? Int
        let sameWindow = value(app, kAXFocusedWindowAttribute).map { CFEqual($0, w) } == true
        let currentField =
          value(app, kAXFocusedUIElementAttribute)
          ?? value(AXUIElementCreateSystemWide(), kAXFocusedUIElementAttribute)
        let sameField = currentField.map { CFEqual($0, field) } == true
        let rejected = !target.valid()
        print(
          appID, "result", String(describing: result), "replacement", correct,
          String(
            format: "capture+check=%.1f dispatch=%.1f observed=%.1f completed=%.1f ms", captured,
            dispatched, observed ?? -1, ended ?? -1), "old selection rejected", rejected)
        print(
          "range available", target.selection != nil, "caret matches",
          caret?.location == expected.utf16.count && caret?.length == 0,
          "lengths match", initialLength == previous.utf16.count && length == expected.utf16.count,
          "invalidated", target.changed, "same window", sameWindow, "same field", sameField)
        guard sameWindow, sameField, correct, rejected, result == .inserted,
          let observed, let ended, Set(NSPasteboard.general.types ?? []) == typesBefore
        else { exit(1) }
        observedTimes.append(observed)
        completedTimes.append(ended)
        previous = expected
      }
      if appID == "com.apple.TextEdit" {
        var selection = CFRange(location: 0, length: previous.utf16.count)
        if let range = AXValueCreate(.cfRange, &selection) {
          AXUIElementSetAttributeValue(field, kAXSelectedTextRangeAttribute as CFString, range)
          if value(field, kAXSelectedTextAttribute) as? String == previous {
            AXUIElementSetAttributeValue(
              field, kAXSelectedTextAttribute as CFString, mark as CFString)
          }
        }
      }
      func summary(_ samples: [Double]) -> String {
        let values = samples.sorted()
        return [0.50, 0.95].map { q in
          String(format: "%.1f", values[Int(ceil(Double(values.count) * q)) - 1])
        }.joined(separator: "/")
      }
      print(
        appID, "n", repeats, "p50/p95 ms observed", summary(observedTimes),
        "completed", summary(completedTimes))
      return
    }
    print(appID, "no matching test field", stage)
    exit(1)
  }
}

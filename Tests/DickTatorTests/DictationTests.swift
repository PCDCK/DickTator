import Core
import XCTest

@testable import DickTator

/// No microphone, focus probes, keyboard events or system pasteboard. Deliver callbacks explicitly.
private final class Fixture: DictationAudio, DictationDisplay {
  typealias Event = AudioCaptureService.Event
  var seconds = 100.0
  var modelAvailable = true
  var deferredLoads = [(Bool) -> Void]()
  var deferLoad = false
  var unloads = 0
  var allowed = true
  var sessions = [(UUID, (Event) -> Void)]()
  var stops = [(UUID, Bool)]()
  var status = [PulseStatus]()
  var manualText = [String]()
  var lastDismiss: (() -> Void)?
  var visible = false
  var focusChecks = 0
  var settings = SettingsStore()
  func makeController() -> DictationController {
    let c = DictationController(
      settings, audio: self, overlay: self,
      permissionsReady: { self.allowed }, captureTarget: { self.focusChecks += 1; return nil },
      now: { self.seconds })
    c.update = { [weak self] in self?.status.append($0) }
    c.load { XCTAssertEqual($0, self.modelAvailable) }
    return c
  }
  func load(completion: @escaping (Bool) -> Void) {
    if deferLoad { deferredLoads.append(completion) }
    else { completion(modelAvailable) }
  }
  func unload() { unloads += 1 }
  func start(_ id: UUID, device: String, language: Language, event: @escaping (Event) -> Void) {
    sessions.append((id, event))
  }
  func stop(_ id: UUID, cancel: Bool) { stops.append((id, cancel)) }
  func shutdown() {}
  func begin(_ code: String) { visible = true }
  func processing() {}
  func volume(_ value: Float) {}
  func draft(_ text: String) {}
  func manual(
    _ text: String, uncertain: Bool, copy: @escaping () -> Void, dismiss: @escaping () -> Void
  ) {
    manualText.append(text)
    lastDismiss = dismiss
  }
  func microphoneError() {}
  func noSpeech() {}
  func hide(immediate: Bool) { visible = false }
  func release(_ controller: DictationController, after duration: TimeInterval = 1.0) {
    controller.handle(.start)
    seconds += duration
    controller.handle(.finish)
  }
}

final class DictationTests: XCTestCase {
  func testManualModeNeverProbesFocusAndRemembersTheChoice() throws {
    let name = "DickTator.test." + UUID().uuidString
    let prefs = try XCTUnwrap(UserDefaults(suiteName: name))
    defer { prefs.removePersistentDomain(forName: name) }
    let f = Fixture()
    f.settings = SettingsStore(prefs)
    XCTAssertTrue(f.settings.automaticInsertion)
    f.settings.automaticInsertion = false
    XCTAssertFalse(SettingsStore(prefs).automaticInsertion)
    let c = f.makeController()
    defer { c.shutdown() }
    f.release(c)
    let send = try XCTUnwrap(f.sessions.first?.1)
    send(.final("Привет!"))
    XCTAssertEqual(f.focusChecks, 0)
    XCTAssertEqual(f.manualText, ["Привет!"])
    XCTAssertEqual(f.status.last, .manual)
  }

  func testSilenceCanBeRetriedAndDoesNotInsert() throws {
    let f = Fixture()
    let c = f.makeController()
    defer { c.shutdown() }
    f.release(c)
    let first = try XCTUnwrap(f.sessions.first?.1)
    first(.final(" "))
    XCTAssertEqual(f.status.last, .noSpeech)
    XCTAssertTrue(f.manualText.isEmpty)
    f.release(c)
    first(.final("Старая фраза"))
    let next = try XCTUnwrap(f.sessions.last?.1)
    next(.final("Новая фраза"))
    XCTAssertEqual(f.manualText, ["Новая фраза"])
  }

  func testInterruptedSecondShortcutCannotCancelPendingResult() throws {
    let f = Fixture()
    let c = f.makeController()
    defer { c.shutdown() }
    f.release(c)
    let send = try XCTUnwrap(f.sessions.first?.1)
    XCTAssertEqual(f.status.last, .processing)
    // The next Option press was refused while the previous result was pending.
    var keys = KeyGesture()
    XCTAssertFalse(c.handle(keys.change([61], shortcut: .rightOption)))
    XCTAssertFalse(c.handle(keys.interrupt()))
    XCTAssertEqual(f.sessions.count, 1)
    XCTAssertEqual(f.stops.map { $0.1 }, [false])
    XCTAssertEqual(f.status.last, .processing)
    send(.final("Результат первой фразы"))
    XCTAssertEqual(f.manualText, ["Результат первой фразы"])
    send(.final("Запоздалый результат"))
    XCTAssertEqual(f.manualText.count, 1)
  }

  func testOldDismissCannotHideNewRecording() throws {
    let f = Fixture()
    let c = f.makeController()
    defer { c.shutdown() }
    f.release(c)
    let send = try XCTUnwrap(f.sessions.first?.1)
    send(.final("Первая"))
    let staleDismiss = try XCTUnwrap(f.lastDismiss)
    c.handle(.start)
    XCTAssertEqual(f.status.last, .listening)
    staleDismiss()
    XCTAssertTrue(f.visible)
    XCTAssertEqual(f.status.last, .listening)
    XCTAssertTrue(c.handle(.cancel))
    XCTAssertFalse(f.visible)
    XCTAssertEqual(f.status.last, .ready)
  }

  func testQuickTapAndLateEvents() throws {
    let f = Fixture()
    let c = f.makeController()
    defer { c.shutdown() }
    f.release(c, after: 0.06)
    XCTAssertEqual(f.stops.map { $0.1 }, [true])
    XCTAssertEqual(f.status.last, .ready)
    let stale = try XCTUnwrap(f.sessions.first?.1)
    f.release(c)
    stale(.started)
    stale(.failed)
    stale(.final("Пропустить"))
    XCTAssertEqual(f.status.last, .processing)
    let fresh = try XCTUnwrap(f.sessions.last?.1)
    fresh(.started)
    fresh(.final("Вторая\nстрока"))
    XCTAssertEqual(f.manualText, ["Вторая строка"])
  }

  func testPermissionLossDiscardsPendingText() throws {
    let f = Fixture()
    let c = f.makeController()
    defer { c.shutdown() }
    f.release(c)
    let send = try XCTUnwrap(f.sessions.first?.1)
    f.allowed = false
    send(.final("Не вставлять"))
    c.handle(.start)
    XCTAssertEqual(f.sessions.count, 1)
    XCTAssertEqual(f.status.last, .ready)
    XCTAssertTrue(f.manualText.isEmpty)
    XCTAssertFalse(f.visible)
  }

  func testUnloadingCancelsProcessingAndRejectsLateResultsAfterReload() throws {
    let f = Fixture()
    let c = f.makeController()
    defer { c.shutdown() }
    f.release(c)
    let stale = try XCTUnwrap(f.sessions.first?.1)
    c.unload()
    c.unload()
    XCTAssertEqual(f.unloads, 1)
    XCTAssertFalse(c.loaded)
    XCTAssertFalse(f.visible)
    XCTAssertFalse(c.handle(.start))
    c.load { XCTAssertTrue($0) }
    XCTAssertTrue(c.handle(.start))
    stale(.final("Пропустить"))
    XCTAssertTrue(f.manualText.isEmpty)
    XCTAssertEqual(f.status.last, .listening)
  }

  func testRevokedInFlightLoadCannotReactivateTheShortcut() throws {
    let f = Fixture()
    f.deferLoad = true
    let c = f.makeController()
    defer {
      f.deferredLoads.removeAll()
      c.shutdown()
    }
    let stale = try XCTUnwrap(f.deferredLoads.first)
    c.unload()
    var completed = false
    c.load { completed = $0 }
    stale(true)
    XCTAssertFalse(c.loaded)
    XCTAssertFalse(c.handle(.start))
    XCTAssertFalse(completed)
    XCTAssertEqual(f.unloads, 1)
    let current = try XCTUnwrap(f.deferredLoads.last)
    current(true)
    XCTAssertTrue(c.loaded)
    XCTAssertTrue(completed)
    XCTAssertTrue(c.handle(.start))
  }

  func testExplicitCancellationStillDiscardsProcessingOnSleep() throws {
    let f = Fixture()
    let c = f.makeController()
    defer { c.shutdown() }
    f.release(c)
    let send = try XCTUnwrap(f.sessions.first?.1)
    c.cancel()
    send(.final("Не вставлять после блокировки"))
    XCTAssertTrue(f.manualText.isEmpty)
    XCTAssertEqual(f.status.last, .ready)
    XCTAssertFalse(f.visible)
  }

  func testCanRetryImmediatelyAfterMicrophoneFailure() throws {
    let f = Fixture()
    let c = f.makeController()
    defer { c.shutdown() }
    XCTAssertTrue(c.handle(.start))
    let stale = try XCTUnwrap(f.sessions.first?.1)
    stale(.failed)
    XCTAssertEqual(f.status.last, .microphoneError)
    XCTAssertFalse(c.handle(.finish))
    f.seconds += 0.3
    XCTAssertTrue(c.handle(.start))
    stale(.failed)
    XCTAssertEqual(f.sessions.count, 2)
    XCTAssertEqual(f.status.last, .listening)
    XCTAssertTrue(c.handle(.cancel))
  }

  func testModelFailureStillPreventsRecording() {
    let f = Fixture()
    f.modelAvailable = false
    let c = f.makeController()
    defer { c.shutdown() }
    XCTAssertFalse(c.handle(.start))
    XCTAssertEqual(f.status.last, .modelError)
    XCTAssertTrue(f.sessions.isEmpty)
    XCTAssertFalse(f.visible)
  }
}

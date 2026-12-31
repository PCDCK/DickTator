import Combine
import Core
import Foundation
import XCTest

@testable import DickTator

final class StudioLifecycleTests: XCTestCase {
  private func withPreferences(_ test: @MainActor (UserDefaults) throws -> Void) throws {
    let name = "DickTator.lifecycle." + UUID().uuidString
    let prefs = try XCTUnwrap(UserDefaults(suiteName: name))
    defer { prefs.removePersistentDomain(forName: name) }
    try MainActor.assumeIsolated { try test(prefs) }
  }

  func testLaunchFilesPreservePathsAndIgnoreProcessFlags() {
    let file = URL(filePath: "/tmp/Файл 1.srt", directoryHint: .notDirectory)
    XCTAssertEqual(LaunchFiles.parse([file.path]), [file])
    XCTAssertEqual(LaunchFiles.parse([file.absoluteString]), [file])
    XCTAssertEqual(LaunchFiles.parse(["--", "-session.dicktator"]).first?.lastPathComponent,
                   "-session.dicktator")
    XCTAssertEqual(LaunchFiles.parse(["one.wav", "two.wav"]).map(\.lastPathComponent),
                   ["one.wav", "two.wav"])
    XCTAssertTrue(LaunchFiles.parse(["-NSOpen", "YES"]).isEmpty)
    XCTAssertTrue(LaunchFiles.parse(["-psn_0_12345"]).isEmpty)
    XCTAssertTrue(LaunchFiles.parse(["https://example.org/clip.wav"]).isEmpty)
    XCTAssertTrue(LaunchFiles.parse(["file://example.org/clip.wav"]).isEmpty)
    XCTAssertTrue(LaunchFiles.parse([]).isEmpty)
  }

  func testCaptureRevalidatesIdentityAfterCheckingSelection() throws {
    let stale = StudioSource.application(OutputProcess(id: 0, pid: 0, name: "Player"))
    let renamed = StudioSource.application(OutputProcess(id: 0, pid: 0, name: "Player 2"))
    let mic = StudioSource.microphone("")
    XCTAssertThrowsError(try StudioSource.validateSelection([]))
    XCTAssertThrowsError(try StudioSource.validateSelection([stale, stale]))
    XCTAssertThrowsError(try StudioSource.validateSelection([stale, renamed]))
    XCTAssertThrowsError(try StudioSource.validateSelection([.system, stale]))
    try StudioSource.validateSelection([mic, stale])
    XCTAssertThrowsError(try StudioSource.validate([mic, stale]))
  }

  func testStaleAndCancelledRequestsNeverReachTheMicrophoneDialog() throws {
    try withPreferences { prefs in
      let job = StudioJob(.record, preferences: prefs)
      let stale = StudioSource.application(OutputProcess(id: 0, pid: 0, name: "Player"))
      let mic = StudioSource.microphone("")
      var requests = 0
      let deny: @MainActor () async -> Bool = {
        requests += 1
        return false
      }
      let deadline = Date().addingTimeInterval(3)
      job.requestMicrophone(for: [mic, stale], authorize: deny)
      while job.running && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.005))
      }
      XCTAssertFalse(job.running)
      XCTAssertFalse(job.error.isEmpty)
      XCTAssertEqual(requests, 0)
      job.requestMicrophone(for: [mic], authorize: deny)
      job.stop()
      job.requestMicrophone(for: [mic], authorize: deny)
      while job.running && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.005))
      }
      XCTAssertFalse(job.running)
      XCTAssertEqual(requests, 1)
      XCTAssertTrue(job.error.contains("микрофон"))
    }
  }

  func testCompactWorkspaceDoesNotInitializeJobsOrDuplicateRecordingLabel() throws {
    try withPreferences { prefs in
      let status = WelcomeStatus()
      let studio = StudioWorkspace(settings: SettingsStore(prefs), status: status, preferences: prefs)
      XCTAssertNil(studio.current)
      studio.stopPlayback()
      studio.suspend(.display)
      let devices = [Microphone(uid: "test", name: "Test", id: 1)]
      studio.updateInputs(devices)
      XCTAssertTrue(status.inputs.isEmpty)
      studio.resume(.display)
      studio.updateInputs(devices)
      XCTAssertFalse(studio.working)
      prefs.set(Language.english.rawValue, forKey: "studio.mic")
      let job = try XCTUnwrap(studio.jobs[.record])
      XCTAssertEqual(job.lanes.first?.language, .english)
      XCTAssertEqual(job.mics, devices)
      job.setSource(nil, index: 0)
      job.setSource(.system, index: 1)
      job.running = true
      job.snapshot.durationMs = 100
      job.snapshot.meters = [.init(level: 37, active: true)]
      job.stateChanged()
      XCTAssertEqual(status.streamStatus, "Идёт запись")
      studio.updateInputs([])
      XCTAssertEqual(job.mics, devices)
      XCTAssertTrue(status.inputs.isEmpty)
      XCTAssertNil(job.meter(job.lanes[0]))
      XCTAssertEqual(job.meter(job.lanes[1])?.level, 37)
      job.snapshot.paused = true
      job.stateChanged()
      XCTAssertEqual(status.streamStatus, "Запись на паузе")
      XCTAssertNil(job.meter(job.lanes[1]))
      job.running = false
      job.stateChanged()
      XCTAssertTrue(job.mics.isEmpty)
      XCTAssertNil(status.streamStatus)
      let captions = try XCTUnwrap(studio.jobs[.live])
      captions.running = true
      captions.snapshot.durationMs = 100
      captions.stateChanged()
      XCTAssertEqual(status.streamStatus, "Субтитры · Слушаю")
    }
  }

  func testDiscoveryDoesNotBlockUIOrRestoreAStaleDeviceAfterLock() throws {
    try withPreferences { prefs in
      let job = StudioJob(.record, preferences: prefs)
      let started = DispatchSemaphore(value: 0)
      let resume = DispatchSemaphore(value: 0)
      let deadline = Date().addingTimeInterval(3)
      job.refresh {
        started.signal()
        _ = resume.wait(timeout: .now() + 3)
        return ([Microphone(uid: "old", name: "old", id: 1)], [])
      }
      while started.wait(timeout: .now()) == .timedOut && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.005))
      }
      XCTAssertLessThan(Date(), deadline)
      job.suspend()
      job.resume()
      job.refresh {
        let uid = Thread.isMainThread ? "main" : "new"
        return ([Microphone(uid: uid, name: uid, id: 2)], [])
      }
      while job.mics.isEmpty && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.005))
      }
      resume.signal()
      RunLoop.main.run(until: Date().addingTimeInterval(0.03))
      XCTAssertEqual(job.mics.map(\.uid), ["new"])
    }
  }

  func testOnlyHiddenNonFloatingWorkThrottlesItsUI() throws {
    try withPreferences { prefs in
      for page in [StudioPage.record, .live, .file, .text] {
        let job = StudioJob(page, preferences: prefs)
        let normal = page.streams ? 0.1 : 0.15
        XCTAssertEqual(job.snapshotInterval, normal)
        job.setPresented(false)
        XCTAssertEqual(job.snapshotInterval, page == .live ? normal : 0.5)
        job.floating = false
        XCTAssertEqual(job.snapshotInterval, 0.5)
        job.stopping = true
        XCTAssertEqual(job.snapshotInterval, normal)
        job.stopping = false
        job.setPresented(true)
        XCTAssertEqual(job.snapshotInterval, normal)
      }
    }
  }

  func testLockDuringFinalImportNeverPublishesLateHistory() throws {
    try withPreferences { prefs in
      let folder = FileManager.default.temporaryDirectory
      let input = folder.appendingPathComponent(UUID().uuidString + ".srt")
      defer { try? FileManager.default.removeItem(at: input) }
      try "1\n00:00:00,100 --> 00:00:00,900\nФраза\n\n"
        .write(to: input, atomically: true, encoding: .utf8)
      let job = StudioJob(.file, preferences: prefs, resources: folder)
      job.selectAudio(input)
      job.translate = false
      // Queue a lock as soon as Rust announces completion, before the
      // asynchronous transfer of the complete transcript to Swift.
      let observation = job.$snapshot.sink { [weak job] state in
        if state.done && state.count == 1 {
          DispatchQueue.main.async { job?.suspend() }
        }
      }
      defer { observation.cancel() }
      job.start()
      let deadline = Date().addingTimeInterval(5)
      while (job.running || job.file != nil) && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.005))
      }
      XCTAssertFalse(job.running)
      XCTAssertNil(job.file)
      job.resume()
      XCTAssertEqual(job.snapshot, StudioSnapshot())
      XCTAssertTrue(job.history.isEmpty)
      XCTAssertTrue(job.error.isEmpty)
    }
  }
}

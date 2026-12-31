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

  func testLocalizedMediaLabelsPreserveIDsAndUserContent() {
    for (raw, english) in [
      ("Дорожка 1 · RU · OPUS · моно · 48000 Гц", "Track 1 · RU · OPUS · mono · 48000 Hz"),
      ("Дорожка 3 · EN · AAC · стерео", "Track 3 · EN · AAC · stereo"),
      ("Дорожка 4 · PCM · 6 кан. · 44100 Гц", "Track 4 · PCM · 6 ch · 44100 Hz"),
    ] {
      let stream = StudioMediaTrack(id: 17, label: raw, language: "en")
      XCTAssertEqual(stream.displayLabel, tr(raw, english))
      XCTAssertEqual(stream.label, raw)
      XCTAssertEqual(stream.id, 17)
      XCTAssertEqual(stream.language, "en")
    }
    let input = Microphone(uid: "1", name: "Микрофон · стерео", id: 7)
    let lane = StudioLane(microphone: true, source: .microphone(input.uid), language: .automatic)
    XCTAssertEqual(lane.title([input]), input.name)
    XCTAssertEqual(StudioError("Не удалось открыть файл").localizedDescription,
                   tr("Не удалось открыть файл", "Unable to open the file"))
    XCTAssertEqual(StudioError("custom").localizedDescription, "custom")
    XCTAssertEqual(StudioCaptureIssue.reason(StudioCaptureIssue.changed),
                   "Источник звука изменился. Обнови список и запусти запись заново.")
  }

  func testAutomaticSpeechDefaultsRespectExplicitTrackSettings() throws {
    try withPreferences { prefs in
      for page in [StudioPage.record, .live] {
        let job = StudioJob(page, preferences: prefs)
        XCTAssertTrue(job.supportsAutomaticLanguage)
        XCTAssertEqual(job.languageOptions, [.automatic, .russian, .english])
        XCTAssertEqual(job.lanes.map(\.language), [.automatic, .automatic])
        job.setSource(.system, index: 1)
        let (config, _) = try job.parameters()
        XCTAssertEqual(config.tracks.map(\.language), ["auto", "auto"])
        XCTAssertEqual(config.tracks.first?.name, tr("Системный микрофон", "System microphone"))
        XCTAssertEqual(config.fallbackLanguage, InterfaceLanguage.current.rawValue)
        job.lanes[0].language = .english
        XCTAssertEqual(try job.parameters().0.fallbackLanguage, InterfaceLanguage.current.rawValue)
      }
      prefs.set("ru", forKey: "studio.mic")
      prefs.set("en", forKey: "studio.app")
      for page in [StudioPage.record, .live] {
        let job = StudioJob(page, preferences: prefs)
        XCTAssertEqual(job.lanes.map(\.language), [.russian, .english])
        XCTAssertNil(try job.parameters().0.fallbackLanguage)
      }
    }
  }

  func testMicrophonePowerRestoresOnlyTheSelectedUIDForThisJob() throws {
    try withPreferences { prefs in
      let chosen = Microphone(uid: "usb-a", name: "USB", id: 7)
      let other = Microphone(uid: "usb-b", name: "USB", id: 7)
      let returned = Microphone(uid: chosen.uid, name: "USB A", id: 19)
      for page in [StudioPage.record, .live] {
        let job = StudioJob(page, preferences: prefs)
        job.updateInputs([chosen])
        job.setSource(.microphone(chosen.uid), index: 0)
        job.toggleMicrophone(index: 0)
        XCTAssertNil(job.lanes[0].source)
        job.updateInputs([other])
        job.toggleMicrophone(index: 0)
        XCTAssertEqual(job.lanes[0].title(job.mics), tr("Микрофон недоступен", "Microphone unavailable"))
        XCTAssertEqual(try job.parameters().1, [.microphone(chosen.uid)])
        job.updateInputs([other, returned])
        XCTAssertEqual(job.lanes[0].title(job.mics), returned.name)
        // The picker can also turn the source off. Power must restore it.
        job.setSource(nil, index: 0)
        job.toggleMicrophone(index: 0)
        XCTAssertEqual(job.lanes[0].source, .microphone(chosen.uid))
        XCTAssertEqual(StudioJob(page, preferences: prefs).lanes[0].source, .microphone(""))
        job.running = true
        job.toggleMicrophone(index: 0)
        XCTAssertEqual(job.lanes[0].source, .microphone(chosen.uid))
        job.running = false
        job.setSource(.microphone(""), index: 0)
        job.toggleMicrophone(index: 0)
        job.toggleMicrophone(index: 0)
        XCTAssertEqual(job.lanes[0].source, .microphone(""))
        job.toggleMicrophone(index: 1)
        XCTAssertNil(job.lanes[1].source)
      }
    }
  }

  func testSubtitleDirectionIsIndependentOfSpeechAndText() throws {
    try withPreferences { prefs in
      let folder = FileManager.default.temporaryDirectory
      let url = folder.appendingPathComponent(UUID().uuidString + ".srt")
      defer { try? FileManager.default.removeItem(at: url) }
      try "1\n00:00:00,100 --> 00:00:00,900\nHello\n\n".write(to: url, atomically: true, encoding: .utf8)
      let files = StudioJob(.file, preferences: prefs, resources: folder)
      XCTAssertEqual(files.language, .automatic)
      XCTAssertTrue(files.supportsAutomaticLanguage)
      files.selectAudio(url)
      XCTAssertEqual(files.languageOptions, [.russian, .english])
      files.language = .english
      files.language = .automatic
      files.translate = false
      XCTAssertEqual(try files.parameters().0.tracks.first?.language, "en")
      XCTAssertNil(try files.parameters().0.fallbackLanguage)
      files.start()
      let deadline = Date().addingTimeInterval(5)
      while files.running && Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.005))
      }
      XCTAssertEqual(files.history.first?.original, "Hello")
      XCTAssertEqual(prefs.string(forKey: "studio.file.subtitleLanguage"), "en")
      XCTAssertNil(prefs.string(forKey: "studio.file.language"))
      prefs.set("ru", forKey: "studio.file.language")
      let reopened = StudioJob(.file, preferences: prefs)
      XCTAssertEqual(reopened.language, .russian)
      reopened.language = .automatic
      reopened.selectAudio(url.deletingPathExtension().appendingPathExtension("VTT"))
      XCTAssertEqual(reopened.language, .english)
      reopened.suspend()
      reopened.resume()
      XCTAssertEqual(reopened.language, .automatic)
      prefs.removeObject(forKey: "studio.file.subtitleLanguage")
      prefs.set("en", forKey: "studio.file.language")
      let upgraded = StudioJob(.file, preferences: prefs)
      XCTAssertEqual(upgraded.language, .english)
      upgraded.language = .automatic
      upgraded.selectAudio(url)
      XCTAssertEqual(upgraded.language, .english)
      prefs.set("auto", forKey: "studio.text.language")
      let text = StudioJob(.text, preferences: prefs)
      text.automaticLanguage = false
      text.input = "Текст"
      text.language = .automatic
      XCTAssertEqual(text.languageOptions, [.russian, .english])
      XCTAssertEqual(try text.parameters().0.tracks.first?.language, "ru")
      XCTAssertNil(try text.parameters().0.fallbackLanguage)
    }
  }

  func testDetectedLanguageFollowsThePhraseAndNeverOverridesManualTracks() throws {
    try withPreferences { prefs in
      let json = """
      [{"track":0,"start":1,"end":2,"original":"Hi","translated":"Привет","language":"en"},
       {"track":0,"start":3,"end":4,"original":"Да","translated":"Yes","language":"ru"},
       {"track":1,"start":4,"end":5,"original":"Old","translated":""}]
      """
      let cues = try JSONDecoder().decode([StudioSnapshot.Cue].self, from: Data(json.utf8))
      let job = StudioJob(.file, preferences: prefs)
      job.tracks = [.init(name: "A", language: "auto"), .init(name: "B", language: "en")]
      XCTAssertEqual(cues.map { job.sourceLanguage(for: $0) }, [.english, .russian, .english])
      XCTAssertNil(cues.last?.language)
      XCTAssertEqual(job.language, .automatic)
      job.tracks = [.init(name: "A", language: "ru")]
      XCTAssertEqual(job.sourceLanguage(for: cues[0]), .russian)
      let meter = #"{"level":1,"active":true,"draft":"","translated":"","language":"ru"}"#
      let decoded = try JSONDecoder().decode(StudioSnapshot.Meter.self, from: Data(meter.utf8))
      XCTAssertEqual(decoded.language, "ru")
      job.snapshot.done = true
      job.snapshot.error = "Обработка отменена"
      XCTAssertEqual(job.activity, tr("Отменено", "Canceled"))
    }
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

  func testAppChoicesUseCoreAudioIdentityAndSwapEntireTracks() throws {
    try withPreferences { prefs in
      let first = OutputProcess(id: 5, pid: 101, name: "Player")
      let renamed = OutputProcess(id: 5, pid: 101, name: "Player 2")
      let second = OutputProcess(id: 6, pid: 102, name: first.name)
      let reusedPID = OutputProcess(id: 7, pid: 101, name: first.name)
      let reusedID = OutputProcess(id: 5, pid: 103, name: first.name)
      for page in [StudioPage.record, .live] {
        let job = StudioJob(page, preferences: prefs)
        job.setSource(.application(first), index: 1)
        job.lanes[1].language = .english
        job.mix(index: 1, percent: 75, muted: true)
        job.lanes.append(.init(microphone: false, source: nil, language: .russian))
        XCTAssertFalse(job.canSwapApps)
        let apps = [renamed, second, reusedPID, reusedID]
        XCTAssertEqual(apps.filter { job.lanes[1].allowsApp($0, in: job.lanes) }, apps)
        XCTAssertEqual(apps.filter { job.lanes[2].allowsApp($0, in: job.lanes) },
                       [second, reusedPID, reusedID])
        // A queued selection from a stale menu cannot duplicate a renamed app.
        job.setSource(.application(renamed), index: 2)
        XCTAssertNil(job.lanes[2].source)
        job.setSource(.application(renamed), index: 1)
        XCTAssertEqual(job.lanes[1].percent, 75)
        XCTAssertTrue(job.lanes[1].muted)
        job.setSource(.application(second), index: 2)
        job.mix(index: 2, percent: 150, muted: false)
        let before = job.lanes
        XCTAssertTrue(job.canSwapApps)
        job.swapApps()
        XCTAssertEqual(job.lanes, [before[0], before[2], before[1]])
        let (config, sources) = try job.parameters()
        XCTAssertEqual(sources, [.microphone(""), .application(second), .application(renamed)])
        XCTAssertEqual(config.tracks.map(\.language), ["auto", "ru", "en"])
        XCTAssertEqual(config.initialGain, [100, 150, 0])
        job.running = true
        job.swapApps()
        job.running = false
        job.saving = true
        job.swapApps()
        XCTAssertEqual(job.lanes, [before[0], before[2], before[1]])
        job.saving = false
        job.swapApps()
        XCTAssertEqual(job.lanes, before)
        job.setSource(.system, index: 2)
        XCTAssertFalse(job.canSwapApps)
        XCTAssertEqual(job.lanes.map(\.source), [.microphone(""), .system])
      }
    }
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
      XCTAssertTrue(job.needsMicrophonePermission)
      XCTAssertEqual(job.feedback, tr("Нет доступа к микрофону. Можно выбрать только звук приложения.",
                                      "Microphone access denied. You can still record app audio."))
      job.error = StudioCaptureIssue.noTap.rawValue
      XCTAssertFalse(job.needsMicrophonePermission)
      job.error = ""
      XCTAssertNil(job.feedback)
    }
  }

  func testAudioReservationsUseDriverIdentityAndLimitPendingTapGroups() throws {
    let devices = StudioDeviceReservations()
    let first = StudioCapture(), second = StudioCapture(), third = StudioCapture()
    let dictation = AudioCaptureService()
    func app(_ id: UInt32, _ pid: Int32, _ name: String = "Player") -> StudioSource {
      .application(OutputProcess(id: id, pid: pid, name: name))
    }
    try devices.reserve(app(1, 11), for: first)
    XCTAssertThrowsError(try devices.reserve(app(1, 11, "Renamed"), for: second))
    XCTAssertNoThrow(try devices.check([app(2, 11), app(1, 22)]))
    try devices.reserve(app(2, 22), for: second)
    XCTAssertThrowsError(try devices.reserve(app(3, 33), for: third))
    // The second group can still connect both of its selected apps.
    try devices.reserve(app(3, 33), for: second)
    try devices.reserve(.microphone("usb-a"), for: dictation)
    XCTAssertThrowsError(try devices.check([.microphone("")]))
    XCTAssertNoThrow(try devices.check([.microphone("usb-b")]))
    devices.releaseLast(for: dictation)
    try devices.reserve(.microphone(""), for: third)
    XCTAssertThrowsError(try devices.reserve(.microphone("usb-b"), for: dictation))
    devices.releaseLast(for: first)
    devices.releaseLast(for: second)
    XCTAssertThrowsError(try devices.check([app(2, 22)]))
    XCTAssertNoThrow(try devices.check([app(3, 33)]))
    devices.releaseLast(for: second)
    devices.releaseLast(for: third)
    XCTAssertNoThrow(try devices.check([app(2, 22), .microphone("")]))
  }

  func testHiddenConnectionTimesOutAndRemainsReservedUntilDriverCloses() throws {
    final class LateInput: StudioInput {
      let opening = DispatchSemaphore(value: 0)
      let answer = DispatchSemaphore(value: 0)
      let closing = DispatchSemaphore(value: 0)
      let close = DispatchSemaphore(value: 0)
      var stops = 0
      func prepare() { XCTFail("Prepared expired input") }
      func activate() { XCTFail("Activated expired input") }
      func attach(_ session: StudioSession) { XCTFail("Attached expired input") }
      func check() {}
      func stop() {
        stops += 1
        closing.signal()
        XCTAssertEqual(close.wait(timeout: .now() + 5), .success)
      }
    }
    try withPreferences { prefs in
      let input = LateInput()
      let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
      defer { try? FileManager.default.removeItem(at: folder) }
      var attempts = 0
      let job = StudioJob(.record, preferences: prefs, resources: folder, connectionTimeout: .milliseconds(500)) {
        attempts += 1
        return StudioCapture { _, _ in
          input.opening.signal()
          XCTAssertEqual(input.answer.wait(timeout: .now() + 5), .success)
          return input
        }
      }
      job.output = folder
      job.setSource(nil, index: 0)
      job.setSource(.system, index: 1)
      job.start()
      XCTAssertEqual(input.opening.wait(timeout: .now() + 3), .success)
      job.setPresented(false)
      let deadline = DispatchTime.now() + 3
      while job.running && DispatchTime.now() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.005))
      }
      XCTAssertFalse(job.running)
      XCTAssertFalse(job.capturing)
      XCTAssertFalse(job.snapshot.loading)
      XCTAssertEqual(job.feedback, tr("Не удалось вовремя подключить звук. Проверь доступ в настройках macOS.",
                                      "Audio connection timed out. Check audio access in macOS settings."))
      XCTAssertNoThrow(try StudioCapture.checkAvailable([.microphone("fixture")]))
      job.setPresented(true)
      job.start()
      XCTAssertFalse(job.running)
      XCTAssertEqual(job.feedback, tr("Источник звука ещё занят. Повтори попытку чуть позже.",
                                      "Audio is still busy. Try again in a moment."))
      input.answer.signal()
      XCTAssertEqual(input.closing.wait(timeout: .now() + 3), .success)
      job.start()
      XCTAssertFalse(job.running)
      XCTAssertEqual(attempts, 1)
      job.suspend()
      input.close.signal()
      let released = DispatchTime.now() + 3
      while (try? StudioCapture.checkAvailable([.system])) == nil && DispatchTime.now() < released {
        RunLoop.main.run(until: Date().addingTimeInterval(0.005))
      }
      XCTAssertNoThrow(try StudioCapture.checkAvailable([.system]))
      job.resume()
      XCTAssertEqual(input.stops, 1)
      XCTAssertNil(job.feedback)
      XCTAssertFalse(job.running)
      XCTAssertFalse(FileManager.default.fileExists(atPath: folder.path))
    }
  }

  func testDelayedDeviceCannotStartAfterCancelLockOrDriverFailure() throws {
    final class Delayed: StudioInput {
      let opening = DispatchSemaphore(value: 0)
      let ready = DispatchSemaphore(value: 0)
      let stopped = DispatchSemaphore(value: 0)
      var fail = false
      var attached = false
      func prepare() {}
      func activate() throws {
        opening.signal()
        guard ready.wait(timeout: .now() + 5) == .success else { throw StudioCaptureIssue.changed }
        if fail { throw StudioCaptureIssue.noTap }
      }
      func attach(_ session: StudioSession) { attached = true }
      func check() {}
      func stop() { stopped.signal() }
    }
    try withPreferences { prefs in
      for scenario in ["escape", "stop", "lock", "failure", "expired"] {
        let input = Delayed()
        input.fail = scenario == "failure"
        let output = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: output) }
        let expired = scenario == "expired"
        let job = StudioJob(.record, preferences: prefs, resources: output,
                            connectionTimeout: expired ? .milliseconds(500) : .seconds(20)) {
          StudioCapture { _, _ in input }
        }
        job.setSource(nil, index: 0)
        job.setSource(.system, index: 1)
        job.output = output
        job.start()
        XCTAssertEqual(input.opening.wait(timeout: .now() + 3), .success)
        XCTAssertTrue(job.preparingAudio)
        XCTAssertFalse(job.capturing)
        XCTAssertEqual(job.activity, tr("Подключаю…", "Connecting…"))
        job.setPresented(false)
        job.cancelVisiblePreparation()
        job.setSource(nil, index: 1)
        XCTAssertTrue(job.running)
        XCTAssertEqual(job.lanes[1].source, .system)
        job.setPresented(true)
        switch scenario {
        case "escape": job.cancelVisiblePreparation()
        case "stop": job.stop()
        case "lock": job.suspend()
        case "expired":
          // Hold the main queue past the deadline. The driver must reject
          // its own late success before the UI timer gets a chance to run.
          XCTAssertEqual(input.stopped.wait(timeout: .now() + .milliseconds(510)), .timedOut)
        default: break
        }
        if !input.fail && !expired { XCTAssertFalse(job.running) }
        input.ready.signal()
        XCTAssertEqual(input.stopped.wait(timeout: .now() + 3), .success)
        let deadline = Date().addingTimeInterval(3)
        while (job.running || (try? StudioCapture.checkAvailable([.system])) == nil) && Date() < deadline {
          RunLoop.main.run(until: Date().addingTimeInterval(0.005))
        }
        XCTAssertFalse(input.attached)
        XCTAssertFalse(job.running)
        XCTAssertFalse(job.snapshot.loading)
        XCTAssertEqual(!job.error.isEmpty, input.fail || expired)
        if expired { XCTAssertEqual(job.feedback, StudioCaptureIssue.timeout.message) }
        XCTAssertNoThrow(try StudioCapture.checkAvailable([.system]))
        XCTAssertFalse(FileManager.default.fileExists(atPath: output.path))
      }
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
      job.snapshot.meters = [.init(level: 37, active: true, language: "en")]
      job.stateChanged()
      XCTAssertEqual(status.streamStatus, tr("Идёт запись", "Recording"))
      studio.updateInputs([])
      XCTAssertEqual(job.mics, devices)
      XCTAssertTrue(status.inputs.isEmpty)
      XCTAssertNil(job.meter(job.lanes[0]))
      XCTAssertEqual(job.meter(job.lanes[1])?.level, 37)
      job.snapshot.paused = true
      job.stateChanged()
      XCTAssertEqual(status.streamStatus, tr("Запись на паузе", "Recording paused"))
      XCTAssertEqual(job.meter(job.lanes[1])?.level, 0)
      XCTAssertEqual(job.meter(job.lanes[1])?.language, "en")
      XCTAssertNil(job.meter(job.lanes[0]))
      job.snapshot.paused = false
      XCTAssertEqual(job.meter(job.lanes[1])?.level, 37)
      XCTAssertEqual(job.meter(job.lanes[1])?.language, "en")
      job.running = false
      XCTAssertNil(job.meter(job.lanes[1]))
      job.stateChanged()
      XCTAssertTrue(job.mics.isEmpty)
      XCTAssertNil(status.streamStatus)
      let captions = try XCTUnwrap(studio.jobs[.live])
      captions.running = true
      captions.snapshot.durationMs = 100
      captions.stateChanged()
      XCTAssertEqual(status.streamStatus, tr("Субтитры · Слушаю", "Captions · Listening"))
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

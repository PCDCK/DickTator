import AVFoundation
import AudioFIFO
import Foundation

// Exercises the app's actual Swift / C / Rust boundary and capture FIFO without
// opening any device, changing the user's audio route or requesting permissions.
@main struct StudioCheck {
  static func wait(_ session: StudioSession) throws -> StudioSnapshot {
    let limit = Date().addingTimeInterval(60)
    while Date() < limit {
      let snapshot = try session.snapshot()
      if snapshot.done {
        precondition(snapshot.error.isEmpty, snapshot.error)
        return snapshot
      }
      Thread.sleep(forTimeInterval: 0.025)
    }
    fatalError("Studio worker timed out")
  }

  static func samples(_ language: String) throws -> [Float] {
    if let directory = ProcessInfo.processInfo.environment["DICKTATOR_TEST_SPEECH"] {
      let file = URL(fileURLWithPath: directory).appendingPathComponent(language + ".pcm")
      return try Data(contentsOf: file).withUnsafeBytes { raw in
        stride(from: 0, to: raw.count, by: 2).map { i in
          Float(raw.loadUnaligned(fromByteOffset: i, as: Int16.self)) / 32768
        }
      }
    }
    return [Float](repeating: 0, count: 8000)
  }

  static func feed(_ pipe: StudioPipe, _ pcm: [Float], stereo: Bool) throws {
    let f = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: 16000,
      channels: stereo ? 2 : 1, interleaved: stereo)!
    let buffer = AVAudioPCMBuffer(pcmFormat: f, frameCapacity: 1024)!
    for start in stride(from: 0, to: pcm.count, by: 1024) {
      let frames = min(1024, pcm.count - start)
      buffer.frameLength = UInt32(frames)
      for i in 0..<frames {
        let raw = buffer.floatChannelData![0]
        if stereo {
          raw[i * 2] = pcm[start + i]
          raw[i * 2 + 1] = pcm[start + i] * 0.75
        } else {
          raw[i] = pcm[start + i]
        }
      }
      pipe.push(buffer.audioBufferList, frames: UInt32(frames))
      Thread.sleep(forTimeInterval: 0.002)
    }
    pipe.finish()
  }

  static func main() throws {
    let temp = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: temp) }
    let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
    for (directory, target) in [("Models", ".build/Models"), ("Translations", "Vendor/Models")] {
      try FileManager.default.createSymbolicLink(
        at: temp.appendingPathComponent(directory), withDestinationURL: root.appendingPathComponent(target))
    }
    let assets = CommandLine.arguments.dropFirst().first.map { URL(fileURLWithPath: $0) } ?? temp
    let ru = StudioTrack(name: "Микрофон", language: "ru")
    let en = StudioTrack(name: "Player", language: "en")
    for (track, source, key) in [
      (ru, "Сегодня хорошая погода.", "weather"), (en, "The weather is nice today.", "погод")
    ] {
      let text = StudioConfig(mode: "text", tracks: [track], translate: true, text: source)
      let session = try StudioSession(text, resources: assets)
      let state = try wait(session)
      let cues = try session.cues()
      precondition(state.count == 1 && state.folder == nil && state.recent == cues)
      precondition(session.text(translated: true).lowercased().contains(key))
      try session.save(to: temp)
      let result = try session.snapshot()
      let folder = URL(fileURLWithPath: result.folder!)
      let translation = try String(contentsOf: folder.appendingPathComponent("translation.txt"),
                                   encoding: .utf8)
      precondition(translation.lowercased().contains(key))
    }
    let hasSpeech = ProcessInfo.processInfo.environment["DICKTATOR_TEST_SPEECH"] != nil
    let config = StudioConfig(mode: "record", tracks: [ru, en], translate: true, output: temp.path)
    let session = try StudioSession(config, resources: assets)
    let pipes = try [StudioPipe(index: 0, rate: 16000, channels: 1),
                     StudioPipe(index: 1, rate: 16000, channels: 2)]
    for pipe in pipes { pipe.attach(session) }
    session.pause(true)
    let paused = try session.snapshot()
    precondition(paused.paused)
    session.pause(false)
    try feed(pipes[0], samples("ru"), stereo: false)
    try feed(pipes[1], samples("en"), stereo: true)
    session.stop()
    let result = try wait(session)
    let folder = URL(fileURLWithPath: result.folder!)
    let mono = try AVAudioFile(forReading: folder.appendingPathComponent("track-01.wav"))
    let pair = try AVAudioFile(forReading: folder.appendingPathComponent("track-02.wav"))
    precondition(mono.processingFormat.channelCount == 1 && pair.processingFormat.channelCount == 2)
    precondition(mono.length == pair.length && mono.length >= 8000)
    if hasSpeech {
      let cues = try session.cues()
      precondition(Set(cues.map(\.track)) == [0, 1])
      precondition(cues.allSatisfy { !$0.translated.isEmpty })
    } else {
      precondition(result.count == 0)
    }
    print("Studio OK · real models, RU ↔ EN, pause, FIFO, \(mono.length) frames, \(result.count) cues")
  }
}

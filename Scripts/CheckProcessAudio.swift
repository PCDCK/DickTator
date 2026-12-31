import AVFoundation
import Foundation

// Opt-in only. Two short-lived helper processes play distinct quiet tones.
// The real StudioCapture opens only those two processes, never a microphone
// or a system-wide tap. Nothing from this check is shipped with the app.
enum ProcessAudioCheck {
  private static let frequencies = [520, 1380]
  private static let rate = 48_000
  private static let missing = StudioError("Не удалось проверить изоляцию звука двух процессов.")

  private final class MeasuredTap: StudioInput {
    let device: StudioInput
    let number: Int
    init(source: StudioSource, index: Int) throws {
      number = index + 1
      print("Track \(number) · creating app tap")
      fflush(stdout)
      device = try StudioCapture.device(source, index: index)
    }
    func prepare() throws {
      print("Track \(number) · starting tap, waiting for system audio access")
      fflush(stdout)
      try device.prepare()
      print("Track \(number) · tap started")
      fflush(stdout)
    }
    func start(_ session: StudioSession) throws { try device.start(session) }
    func check() throws { try device.check() }
    func stop() { device.stop() }
  }

  private static func samples(_ frequency: Int) -> [Float] {
    (0..<rate).map { Float(0.012 * sin(2 * .pi * Double(frequency * $0) / Double(rate))) }
  }

  // Analyze 100 ms windows separately so phase changes or silence at the
  // start of capture don't hide a tone. Both frequencies have integer cycles.
  private static func peak(_ pcm: [Float], rate: Double, hz: Int) -> Double {
    let size = Int((rate / 10).rounded())
    guard size > 0, pcm.count >= size else { return 0 }
    let omega = 2 * Double.pi * Double(hz) / rate
    var result = 0.0
    for start in stride(from: 0, through: pcm.count - size, by: size) {
      var real = 0.0, imag = 0.0
      for i in 0..<size {
        let value = Double(pcm[start + i])
        real += value * cos(omega * Double(i))
        imag += value * sin(omega * Double(i))
      }
      result = max(result, 2 * hypot(real, imag) / Double(size))
    }
    return result
  }

  static func checkAnalysis() {
    let a = samples(frequencies[0])
    let b = samples(frequencies[1])
    let mix = zip(a, b).map { $0 + $1 }
    for i in 0...1 {
      let f = frequencies[i]
      precondition(abs(peak(i == 0 ? a : b, rate: Double(rate), hz: f) - 0.012) < 0.00001)
      precondition(peak(i == 0 ? b : a, rate: Double(rate), hz: f) < 0.00001)
      precondition(abs(peak(mix, rate: Double(rate), hz: f) - 0.012) < 0.00001)
    }
    print("Offline process signal analysis OK · 520 Hz and 1380 Hz")
  }

  static func playTone() throws {
    let args = CommandLine.arguments
    guard args.count == 4, let hz = Int(args[2]), frequencies.contains(hz),
      let parent = pid_t(args[3]), parent == getppid()
    else { throw missing }
    let engine = AVAudioEngine()
    let player = AVAudioPlayerNode()
    let format = AVAudioFormat(standardFormatWithSampleRate: Double(rate), channels: 2)!
    let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: UInt32(rate))!
    buffer.frameLength = buffer.frameCapacity
    let tone = samples(hz)
    for i in 0...1 { buffer.floatChannelData![i].update(from: tone, count: tone.count) }
    engine.attach(player)
    engine.connect(player, to: engine.mainMixerNode, format: format)
    try engine.start()
    defer { player.stop(); engine.stop() }
    player.scheduleBuffer(buffer, at: nil, options: .loops)
    player.play()
    let limit = Date().addingTimeInterval(35)
    while Date() < limit && getppid() == parent { Thread.sleep(forTimeInterval: 0.1) }
  }

  private static func wait(_ timeout: Double, until ready: () throws -> Bool) throws {
    let deadline = Date().addingTimeInterval(timeout)
    while try !ready() {
      guard Date() < deadline else { throw missing }
      RunLoop.current.run(until: Date().addingTimeInterval(0.04))
    }
  }

  static func measure(_ root: URL) throws {
    guard OutputProcess.supported else { throw StudioError("Нужна macOS 14.2 или новее.") }
    var children: [Process] = []
    defer {
      for child in children where child.isRunning { child.terminate(); child.waitUntilExit() }
    }
    for hz in frequencies {
      let child = Process()
      child.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
      child.arguments = ["--play-test-tone", String(hz), String(getpid())]
      try child.run()
      children.append(child)
    }
    var selected: [StudioSource] = []
    try wait(5) {
      guard children.allSatisfy(\.isRunning) else { throw missing }
      let apps = OutputProcess.available()
      selected = children.compactMap { child in
        apps.first(where: { $0.pid == child.processIdentifier }).map(StudioSource.application)
      }
      return selected.count == 2
    }
    print("Selected two playing test processes")
    let capture = StudioCapture(makeInput: MeasuredTap.init)
    let tracks = frequencies.map { StudioTrack(name: "\($0) Hz", language: "en") }
    let config = StudioConfig(mode: "record", tracks: tracks, translate: false, output: root.path)
    var started: Result<StudioSession, Error>?
    capture.start(config: config, sources: selected, resources: root) { started = $0 }
    defer { capture.stop() }
    do { try wait(20) { started != nil } }
    catch {
      guard capture.cancelPreparation() else { throw error }
      let files = try FileManager.default.contentsOfDirectory(atPath: root.path)
      precondition(!files.contains { $0.hasPrefix("DickTator-") })
      print("Tap preparation pending after 20 s · cancelled without creating a recording")
      throw StudioError("Доступ к звуку не получен за 20 секунд. Проверь разрешение и повтори проверку.")
    }
    let session = try started!.get()
    let end = Date().addingTimeInterval(2)
    try wait(3) { try session.snapshot().done || Date() >= end }
    guard children.allSatisfy(\.isRunning) else { throw missing }
    capture.stop()
    try wait(30) { try session.snapshot().done }
    let state = try session.snapshot()
    if !state.error.isEmpty { throw StudioError(state.error) }
    guard let folder = state.folder else { throw missing }
    for i in 0...1 {
      let url = URL(fileURLWithPath: folder).appendingPathComponent("track-0\(i + 1).wav")
      let file = try AVAudioFile(forReading: url)
      let format = file.processingFormat
      guard file.length >= Int64(format.sampleRate / 2), file.length <= Int64(format.sampleRate * 30),
        let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: UInt32(file.length))
      else { throw missing }
      try file.read(into: buffer)
      for channel in 0..<Int(format.channelCount) {
        let pcm = Array(UnsafeBufferPointer(start: buffer.floatChannelData![channel],
                                            count: Int(buffer.frameLength)))
        let own = peak(pcm, rate: format.sampleRate, hz: frequencies[i])
        let other = peak(pcm, rate: format.sampleRate, hz: frequencies[1 - i])
        print("Track \(i + 1) · channel \(channel + 1) · \(frequencies[i]) Hz \(own), other \(other)")
        guard own > 0.0001, own > other * 10 else { throw missing }
      }
    }
    print("Core Audio isolation OK · two playing processes")
  }
}

import AVFoundation
import AudioFIFO
import AudioToolbox
import Core

private final class Stream {
  let ring: OpaquePointer
  let signal: DispatchSourceUserDataAdd
  private let buffer: AVAudioPCMBuffer
  private let resampler: PCMConverter
  private var session: RecognitionSession?
  private var detectsLanguage = false
  private var lastLanguage: Language?
  private let handler: (AudioCaptureService.Event) -> Void

  init(
    format: AVAudioFormat, queue: DispatchQueue,
    handler: @escaping (AudioCaptureService.Event) -> Void
  ) throws {
    resampler = try PCMConverter(format)
    guard format.commonFormat == .pcmFormatFloat32, !format.isInterleaved,
      let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 8192),
      let ring = fifo_create(format.channelCount)
    else { throw AudioIssue.format }
    self.buffer = buffer
    self.ring = ring
    self.handler = handler
    signal = DispatchSource.makeUserDataAddSource(queue: queue)
    signal.setEventHandler { [weak self] in self?.drain(final: false) }
    signal.activate()
  }
  deinit {
    signal.cancel()
    fifo_destroy(ring)
  }

  func begin(_ model: TinyASREngine?, _ language: Language) {
    guard !fifo_cancelled(ring) else { return }
    do {
      guard let model else { throw RecognitionError.model }
      session = try model.makeSession(language: language)
      detectsLanguage = language == .automatic
      lastLanguage = nil
    } catch { abort(error) }
  }

  private func abort(_ error: Error) {
    fifo_cancel(ring)
    session = nil
    // TinyLID is loaded on demand. A damaged detector must not look like
    // a microphone failure or prevent retrying with an explicit language.
    handler(error is RecognitionError ? .modelError : .failed)
  }

  // Only the serial recognition queue reads the FIFO or touches the C session.
  func drain(final: Bool) {
    guard let session, !fifo_cancelled(ring) else { return }
    do {
      var peak: Float = 0
      var gotAudio = false
      while !fifo_cancelled(ring) {
        guard !fifo_failed(ring) else { throw AudioIssue.overflow }
        buffer.frameLength = buffer.frameCapacity
        let length = fifo_read(ring, buffer.mutableAudioBufferList)
        if length == 0 { break }
        gotAudio = true
        buffer.frameLength = length
        let pcm = try resampler.convert(buffer)
        if !pcm.isEmpty {
          let power = pcm.reduce(Float.zero) { $0 + $1 * $1 } / Float(pcm.count)
          peak = max(peak, sqrtf(power))
          let text = try session.push(pcm)
          let language = detectsLanguage ? session.detectedLanguage : nil
          // The language can be confirmed before the next word is available.
          // Only send changes, and keep the prior draft on a badge-only event.
          if text != nil || language != lastLanguage {
            lastLanguage = language
            handler(.draft(text, language: language))
          }
        }
      }
      guard !fifo_cancelled(ring), !fifo_failed(ring) else { throw AudioIssue.overflow }
      if final {
        let tail = try resampler.convert(nil)
        if !tail.isEmpty { _ = try session.push(tail) }
        let text = try session.finish()
        // A short utterance may yield a language only when the decoder flushes.
        let language = session.detectedLanguage ?? lastLanguage
        self.session = nil
        handler(.final(text, language: language))
      } else if gotAudio {
        handler(.volume(min(1, sqrtf(peak * 5))))
      }
    } catch { if !fifo_cancelled(ring) { abort(error) } }
  }
}

final class AudioCaptureService {
  enum Event {
    case started
    case volume(Float)
    case draft(String?, language: Language? = nil)
    case final(String, language: Language? = nil)
    case modelError
    case failed
  }
  private let capture: DispatchQueue
  private let recognition = DispatchQueue(label: "DickTator.asr", qos: .userInitiated)
  // Device discovery and prepare() can block the capture queue. Invalidate
  // a pending start immediately on key-up, without locking any PCM path.
  private let requestLock = NSLock()
  private var requestedID: UUID?
  private var model: TinyASREngine?  // recognition queue
  private var engine: AVAudioEngine?  // capture queue
  private var stream: Stream?
  private var observer: NSObjectProtocol?
  private var watchdog: DispatchSourceTimer?
  private var activeID: UUID?

  init(captureTarget: DispatchQueue? = nil) {
    capture = DispatchQueue(label: "DickTator.capture", qos: .userInitiated, target: captureTarget)
  }

  private func checkRequest(_ id: UUID) throws {
    guard requestLock.withLock({ requestedID == id }) else { throw CancellationError() }
  }

  func load(completion: @escaping (Bool) -> Void) {
    recognition.async {
      do {
        guard let path = Bundle.main.resourceURL else { throw RecognitionError.model }
        let model = try TinyASREngine(directory: path.appendingPathComponent("Models"))
        // Check that a session can be created without decoding a synthetic
        // utterance at every launch. Real sessions still prime normally.
        _ = try model.makeSession(prime: false)
        self.model = model
        DispatchQueue.main.async { completion(true) }
      } catch { DispatchQueue.main.async { completion(false) } }
    }
  }

  func unload() {
    // Serialized with loading and recognition. A cancelled session retains
    // its own model until its last audio buffer has been released.
    recognition.async { [self] in model = nil }
  }

  func start(_ id: UUID, device: String, language: Language, event: @escaping (Event) -> Void) {
    let deliver: (Event) -> Void = { result in DispatchQueue.main.async { event(result) } }
    requestLock.withLock { requestedID = id }
    capture.async { [self] in
      guard engine == nil else {
        deliver(.failed)
        return
      }
      do {
        try checkRequest(id)
        guard AVCaptureDevice.authorizationStatus(for: .audio) == .authorized else { throw AudioIssue.input }
        let engine = AVAudioEngine()
        let input = engine.inputNode
        if !device.isEmpty {
          guard let info = Microphone.available().first(where: { $0.uid == device }),
            let unit = input.audioUnit
          else { throw AudioIssue.input }
          var selected = info.id
          guard
            AudioUnitSetProperty(
              unit, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global,
              0, &selected, UInt32(MemoryLayout.size(ofValue: selected))) == noErr
          else { throw AudioIssue.input }
        }
        let format = input.outputFormat(forBus: 0)
        try checkRequest(id)
        guard format.sampleRate > 0, format.channelCount > 0 else { throw AudioIssue.input }
        let pipe = try Stream(format: format, queue: recognition, handler: deliver)
        self.engine = engine
        stream = pipe
        activeID = id
        recognition.async { pipe.begin(self.model, language) }
        input.installTap(onBus: 0, bufferSize: 1024, format: nil) { buffer, _ in
          fifo_push(pipe.ring, buffer.audioBufferList, buffer.frameLength)
          pipe.signal.add(data: 1)
        }
        engine.prepare()
        try checkRequest(id)
        try engine.start()
        observer = NotificationCenter.default.addObserver(
          forName: .AVAudioEngineConfigurationChange,
          object: engine, queue: nil
        ) { [weak self] _ in
          self?.stop(id, cancel: true)
          deliver(.failed)
        }
        var last: UInt32 = 0
        let timer = DispatchSource.makeTimerSource(queue: capture)
        timer.schedule(deadline: .now() + 1.8, repeating: 1.0)
        timer.setEventHandler { [weak self] in
          guard let self, self.activeID == id else { return }
          let received = fifo_count(pipe.ring)
          if received == last || !engine.isRunning || fifo_failed(pipe.ring)
            || AVCaptureDevice.authorizationStatus(for: .audio) != .authorized
          {
            self.teardown(cancel: true)
            deliver(.failed)
          }
          last = received
        }
        watchdog = timer
        timer.resume()
        deliver(.started)
      } catch {
        teardown(cancel: true)
        // A release before startup has no samples. Cancelled controllers
        // have already retired their token and ignore this empty result.
        deliver(error is CancellationError ? .final("") : .failed)
      }
    }
  }

  func stop(_ id: UUID, cancel: Bool) {
    requestLock.withLock { if requestedID == id { requestedID = nil } }
    capture.async { [self] in
      guard activeID == id else { return }
      teardown(cancel: cancel)
    }
  }

  private func teardown(cancel: Bool) {
    guard let pipe = stream else { return }
    activeID = nil
    watchdog?.cancel()
    watchdog = nil
    if let observer { NotificationCenter.default.removeObserver(observer) }
    observer = nil
    if cancel { fifo_cancel(pipe.ring) }
    engine?.stop()
    engine?.inputNode.removeTap(onBus: 0)
    engine = nil
    pipe.signal.cancel()
    stream = nil
    recognition.async { if !cancel { pipe.drain(final: true) } }
  }
  func shutdown() {
    requestLock.withLock { requestedID = nil }
    capture.sync { teardown(cancel: true) }
    recognition.sync { model = nil }
  }
}

import CTinyASR
import CryptoKit
import Foundation

public enum RecognitionError: Error {
  case model, session, response
}

public enum Language: String, CaseIterable {
  case russian = "ru"
  case english = "en"
  public var name: String { self == .russian ? "Русский" : "Английский" }
}

/// Confine the model and all its sessions to the recognition queue.
public final class TinyASREngine {
  fileprivate let model: OpaquePointer
  public static let threads: UInt32 = 4
  public init(directory: URL, threads: UInt32 = TinyASREngine.threads) throws {
    guard tinyasr_version() == 10 else { throw RecognitionError.model }
    let asr = directory.appendingPathComponent("en-ru-uk.tzf")
    let vad = directory.appendingPathComponent("silero_vad.onnx")
    try Self.verify(asr)
    try Self.verify(vad)
    var error = [CChar](repeating: 0, count: 512)
    guard let loaded = tinyasr_load_file(asr.path, vad.path, &error, 512) else {
      throw RecognitionError.model
    }
    model = loaded
    tinyasr_set_threads(model, threads)
  }
  private static func verify(_ url: URL) throws {
    let handle = try FileHandle(forReadingFrom: url)
    defer { try? handle.close() }
    var hash = SHA256()
    while let block = try handle.read(upToCount: 262144), !block.isEmpty {
      hash.update(data: block)
    }
    let digest = hash.finalize().map { String(format: "%02x", $0) }.joined()
    guard dictation_matches_model(url.lastPathComponent, digest)
    else { throw RecognitionError.model }
  }
  public func warmUp() throws {
    let session = try makeSession()
    _ = try session.push((0..<16000).map { Float(sin(Double($0) * 0.083) * 0.1) })
    _ = try session.finish()
  }
  public func makeSession(language: Language = .russian, prime: Bool = true) throws
    -> RecognitionSession
  {
    try RecognitionSession(self, language: language, prime: prime)
  }
  deinit { tinyasr_free(model) }
}

public final class RecognitionSession {
  // The Rust decoder borrows its model. Keep it alive through dictation_free.
  private let owner: TinyASREngine
  private var handle: OpaquePointer?

  fileprivate init(_ engine: TinyASREngine, language: Language, prime: Bool) throws {
    owner = engine
    guard let session = dictation_new(engine.model, language.rawValue, prime) else {
      throw RecognitionError.session
    }
    handle = session
  }

  public func push(_ samples: [Float]) throws -> String? {
    guard let handle else { throw RecognitionError.session }
    var preview: UnsafePointer<CChar>?
    let ok = samples.withUnsafeBufferPointer {
      dictation_push(handle, $0.baseAddress, $0.count, &preview)
    }
    guard ok else { throw RecognitionError.response }
    return preview.map { String(cString: $0) }
  }

  public func finish() throws -> String {
    guard let handle else { throw RecognitionError.session }
    defer {
      dictation_free(handle)
      self.handle = nil
    }
    guard let result = dictation_finish(handle) else { throw RecognitionError.response }
    return String(cString: result)
  }

  deinit { if let handle { dictation_free(handle) } }
}

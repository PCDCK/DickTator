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

struct Word: Decodable, Equatable {
  let text: String
  let join: Bool?
  let start, end: Double?
}

private struct Event: Decodable {
  let type: String
  let open, tail, words: [Word]?
  let p: Double?
}

struct Transcript {
  private var fixed = ""
  private var last: Word?
  private var draft: [Word] = []
  private(set) var endProbability: Double?
  var final: String { fixed }
  var preview: String {
    var line = String(fixed.suffix(300))
    Self.append(draft, to: &line)
    return line
  }

  private static func append(_ words: [Word], to text: inout String) {
    for word in words {
      let fragment = word.text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
      guard let first = fragment.first else { continue }
      if word.join != true, let previous = text.last,
        !".,?!:;…%)]}»".contains(first), !"«([{".contains(previous)
      {
        text.append(" ")
      }
      text += fragment
    }
  }

  mutating func apply(_ data: Data) throws {
    for event in try JSONDecoder().decode([Event].self, from: data) {
      switch event.type {
      case "commit", "replace":
        guard var words = event.words else { throw RecognitionError.response }
        if event.type == "replace" {
          fixed = ""
          last = nil
        }
        // Only deduplicate an identical timed boundary, never a spoken repetition.
        if let first = words.first, first.start != nil, first.end != nil, first == last {
          words.removeFirst()
        }
        Self.append(words, to: &fixed)
        if let word = words.last { last = word }
        draft = []
      case "partial":
        draft = (event.open ?? []) + (event.tail ?? [])
      case "eou": endProbability = event.p
      default: throw RecognitionError.response
      }
    }
  }
}

/// Confine the model and all its sessions to the recognition queue.
public final class TinyASREngine {
  fileprivate let model: OpaquePointer
  public static let threads: UInt32 = 4
  public init(directory: URL, threads: UInt32 = TinyASREngine.threads) throws {
    guard tinyasr_version() == 10 else { throw RecognitionError.model }
    let asr = directory.appendingPathComponent("en-ru-uk.tzf")
    let vad = directory.appendingPathComponent("silero_vad.onnx")
    try Self.verify(asr, "78ab8bfdf294829dcc804ec9403283bb9ce4e69483ea59812c49ea5934b7ee69")
    try Self.verify(vad, "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31")
    var error = [CChar](repeating: 0, count: 512)
    guard let loaded = tinyasr_load_file(asr.path, vad.path, &error, 512) else {
      throw RecognitionError.model
    }
    model = loaded
    tinyasr_set_threads(model, threads)
  }
  private static func verify(_ url: URL, _ expected: String) throws {
    let handle = try FileHandle(forReadingFrom: url)
    defer { try? handle.close() }
    var hash = SHA256()
    while let block = try handle.read(upToCount: 262144), !block.isEmpty {
      hash.update(data: block)
    }
    guard hash.finalize().map({ String(format: "%02x", $0) }).joined() == expected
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
    let session = try RecognitionSession(self, language: language)
    if prime { _ = try session.push(Array(repeating: 0, count: 3200)) }
    return session
  }
  deinit { tinyasr_free(model) }
}

public final class RecognitionSession {
  private let owner: TinyASREngine
  private var handle: OpaquePointer?
  private var transcript = Transcript()

  fileprivate init(_ engine: TinyASREngine, language: Language) throws {
    owner = engine
    var error = [CChar](repeating: 0, count: 512)
    guard
      let session = tinyasr_session_new(
        engine.model, language.rawValue,
        {
          Double(DispatchTime.now().uptimeNanoseconds) * 1e-9
        }, 4, 0, &error, 512)
    else { throw RecognitionError.session }
    handle = session
  }
  private func consume(_ result: UnsafePointer<CChar>?) throws -> Bool {
    guard let result else { throw RecognitionError.response }
    if result[0] == 91 && result[1] == 93 { return false }
    let copy = Data(bytes: result, count: strlen(result))
    try transcript.apply(copy)
    return true
  }
  public func push(_ samples: [Float]) throws -> String? {
    guard let handle else { throw RecognitionError.session }
    let changed = try samples.withUnsafeBufferPointer {
      try consume(tinyasr_session_push(handle, $0.baseAddress, $0.count))
    }
    return changed ? transcript.preview : nil
  }
  public func finish() throws -> String {
    guard let handle else { throw RecognitionError.session }
    defer {
      tinyasr_session_free(handle)
      self.handle = nil
    }
    _ = try consume(tinyasr_session_finish(handle))
    return transcript.final
  }
  deinit { if let handle { tinyasr_session_free(handle) } }
}

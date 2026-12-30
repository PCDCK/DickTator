import XCTest

@testable import Core

final class RecognitionTests: XCTestCase {
  func testEvents() throws {
    var t = Transcript()
    try t.apply(Data(#"[{"type":"partial","open":[{"text":"На"}],"tail":[{"text":"днях"}]}]"#.utf8))
    XCTAssertEqual(t.preview, "На днях")
    try t.apply(
      Data(
        #"[{"type":"commit","words":[{"text":"На"},{"text":"днях","start":1,"end":2}]},{"type":"eou","p":0.95},{"type":"partial","open":[],"tail":[{"text":"да"}]}]"#
          .utf8))
    XCTAssertEqual(t.preview, "На днях да")
    XCTAssertEqual(t.final, "На днях")
    XCTAssertEqual(t.endProbability, 0.95)
    try t.apply(
      Data(
        #"[{"type":"commit","words":[{"text":"днях","start":1,"end":2},{"text":"да"},{"text":"да"},{"text":"!"}]}]"#
          .utf8))
    XCTAssertEqual(t.final, "На днях да да!")
    try t.apply(
      Data(
        #"[{"type":"replace","words":[{"text":" На  днях "},{"text":"."},{"text":"Mac"},{"text":"Book","join":true}]}]"#
          .utf8))
    XCTAssertEqual(t.final, "На днях. MacBook")
    XCTAssertThrowsError(try t.apply(Data("broken".utf8)))
  }
  func testDisabledOrDamagedModel() throws {
    let path = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try FileManager.default.createDirectory(at: path, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: path) }
    XCTAssertThrowsError(try TinyASREngine(directory: path))
    try Data([0, 1, 2]).write(to: path.appendingPathComponent("en-ru-uk.tzf"))
    XCTAssertThrowsError(try TinyASREngine(directory: path))
  }
  func testRealEngineSilence() throws {
    let path = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent(
        ".build/Models")
    let model = try TinyASREngine(directory: path)
    try model.warmUp()
    for _ in 0..<10 {
      let session = try model.makeSession()
      _ = try session.push(Array(repeating: 0, count: 32000))
      XCTAssertEqual(try session.finish(), "")
      XCTAssertThrowsError(try session.finish())
      XCTAssertThrowsError(try session.push([0]))
    }
  }
}

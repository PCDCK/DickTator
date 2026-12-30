import XCTest

@testable import Core

final class RecognitionTests: XCTestCase {
  // Event formatting and boundary cases are tested in Shared/src/lib.rs.
  func testSessionRetainsModelAndHandlesEmptyInput() throws {
    let path = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent(".build/Models")
    for language in Language.allCases {
      let session = try TinyASREngine(directory: path).makeSession(language: language, prime: false)
      XCTAssertNil(try session.push([]))
      XCTAssertEqual(try session.finish(), "")
      XCTAssertThrowsError(try session.push([]))
      XCTAssertThrowsError(try session.finish())
    }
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

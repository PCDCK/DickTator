import AppKit
import Core
import XCTest

@testable import DickTator

final class PasteConfirmationTests: XCTestCase {
  func testEarlyAndDelayedAcceptanceAndAmbiguousTimeout() throws {
    for confirmedOn in [1, 2, 3, 0] {
      let board = NSPasteboard.withUniqueName()
      defer { board.releaseGlobally() }
      XCTAssertTrue(board.setString("Оригинал", forType: .string))
      let tx = try XCTUnwrap(PasteTransaction("Тест", board: board))
      let service = TextInsertionService()
      let done = expectation(description: "Confirmation \(confirmedOn)")
      var checks = 0
      service.confirmPaste(tx) {
        checks += 1
        XCTAssertTrue(tx.active)
        XCTAssertEqual(board.string(forType: .string), "Тест")
        return checks == confirmedOn
      } completion: { outcome in
        XCTAssertEqual(outcome, confirmedOn == 0 ? .verify : .inserted)
        XCTAssertEqual(board.string(forType: .string), "Оригинал")
        XCTAssertFalse(tx.active)
        done.fulfill()
      }
      wait(for: [done], timeout: 3)
      XCTAssertEqual(checks, confirmedOn == 0 ? 3 : confirmedOn)
      withExtendedLifetime(service) {}
    }
  }

  func testUserCopyStopsChecksAndIsPreserved() throws {
    let board = NSPasteboard.withUniqueName()
    defer { board.releaseGlobally() }
    let service = TextInsertionService()
    let tx = try XCTUnwrap(PasteTransaction("Тест", board: board))
    let done = expectation(description: "Lost ownership")
    service.confirmPaste(tx) {
      XCTFail("No more AX probes after ownership changed")
      return true
    } completion: { result in
      XCTAssertEqual(result, .verify)
      done.fulfill()
    }
    board.clearContents()
    XCTAssertTrue(board.setString("Новая копия", forType: .string))
    wait(for: [done], timeout: 2)
    XCTAssertEqual(board.string(forType: .string), "Новая копия")
    withExtendedLifetime(service) {}
  }

  func testCancelledProbeCannotRestoreOrCompleteNextPaste() throws {
    let board = NSPasteboard.withUniqueName()
    defer { board.releaseGlobally() }
    XCTAssertTrue(board.setString("Оригинал", forType: .string))
    let service = TextInsertionService()
    let old = try XCTUnwrap(PasteTransaction("Отмена", board: board))
    service.confirmPaste(old) {
      XCTFail("Cancelled paste must not check anything")
      return true
    } completion: { _ in
      XCTFail("Stale completion")
    }
    service.restore()
    XCTAssertEqual(board.string(forType: .string), "Оригинал")
    let fresh = try XCTUnwrap(PasteTransaction("Новая", board: board))
    let done = expectation(description: "New paste")
    service.confirmPaste(fresh) {
      XCTAssertEqual(board.string(forType: .string), "Новая")
      return true
    } completion: { result in
      XCTAssertEqual(result, .inserted)
      done.fulfill()
    }
    wait(for: [done], timeout: 2)
    XCTAssertEqual(board.string(forType: .string), "Оригинал")
    withExtendedLifetime(service) {}
  }
}

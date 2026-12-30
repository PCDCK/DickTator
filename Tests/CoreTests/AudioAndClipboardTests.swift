import AVFoundation
import AppKit
import AudioFIFO
import XCTest

@testable import Core

final class AudioAndClipboardTests: XCTestCase {
  func testResampling() throws {
    for rate in [16000, 44100, 48000, 96000] {
      let format = try XCTUnwrap(
        AVAudioFormat(standardFormatWithSampleRate: Double(rate), channels: 2))
      let converter = try PCMConverter(format)
      let frames = rate / 10
      let buffer = try XCTUnwrap(
        AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(frames)))
      buffer.frameLength = buffer.frameCapacity
      for i in 0..<frames {
        for channel in 0..<2 {
          buffer.floatChannelData![channel][i] = Float(1.5 * sin(Double(i) * 0.1))
        }
      }
      var output: [Float] = []
      for _ in 0..<10 { output += try converter.convert(buffer) }
      output += try converter.convert(nil)
      XCTAssertEqual(Double(output.count), 16000, accuracy: 10)
      XCTAssertTrue(output.contains { $0 > 0.9 })
      XCTAssertTrue(output.allSatisfy { abs($0) <= 1 })
    }
  }

  func testAudioFIFO() throws {
    let q = try XCTUnwrap(fifo_create(1))
    defer { fifo_destroy(q) }
    let format = try XCTUnwrap(AVAudioFormat(standardFormatWithSampleRate: 48000, channels: 1))
    let buf = try XCTUnwrap(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 32))
    buf.frameLength = 32
    for i in 0..<1000 {
      buf.floatChannelData![0][0] = Float(i)
      fifo_push(q, buf.audioBufferList, buf.frameLength)
      buf.floatChannelData![0][0] = -1
      XCTAssertEqual(fifo_read(q, buf.mutableAudioBufferList), 32)
      XCTAssertEqual(buf.floatChannelData![0][0], Float(i))
    }
    XCTAssertFalse(fifo_failed(q))
    for _ in 0..<33 { fifo_push(q, buf.audioBufferList, buf.frameLength) }
    XCTAssertTrue(fifo_failed(q))
    fifo_cancel(q)
    XCTAssertTrue(fifo_cancelled(q))
  }

  func testClipboardWithMultipleTypes() throws {
    let board = NSPasteboard.withUniqueName()
    defer { board.releaseGlobally() }
    let item = NSPasteboardItem()
    item.setString("Оригинал", forType: .string)
    let custom = NSPasteboard.PasteboardType("ru.elaylama.dicktator.test")
    item.setData(Data([42, 7]), forType: custom)
    board.writeObjects([item])
    let tx = try XCTUnwrap(PasteTransaction("Проверка", board: board))
    XCTAssertTrue(tx.active)
    XCTAssertEqual(board.string(forType: .string), "Проверка")
    for marker in ["TransientType", "ConcealedType"] {
      XCTAssertTrue(board.types?.contains(.init("org.nspasteboard." + marker)) == true)
    }
    tx.restore()
    XCTAssertEqual(board.string(forType: .string), "Оригинал")
    XCTAssertEqual(board.data(forType: custom), Data([42, 7]))
  }
  func testClipboardRaceAndPrivateItem() throws {
    let board = NSPasteboard.withUniqueName()
    defer { board.releaseGlobally() }
    let tx = try XCTUnwrap(PasteTransaction("Проверка", board: board))
    board.clearContents()
    board.setString("Новая копия", forType: .string)
    tx.restore()
    XCTAssertEqual(board.string(forType: .string), "Новая копия")
    board.clearContents()
    board.setData(Data(), forType: .init("org.nspasteboard.ConcealedType"))
    let before = board.changeCount
    XCTAssertNil(PasteTransaction("Тест", board: board))
    XCTAssertEqual(before, board.changeCount)
  }
}

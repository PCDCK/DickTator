import AVFoundation

public enum AudioIssue: Error { case format, conversion, input, overflow }

/// One converter per stream. Drain delayed samples once after the last buffer.
public final class PCMConverter {
  private let converter: AVAudioConverter
  private let output: AVAudioPCMBuffer
  public init(_ source: AVAudioFormat) throws {
    guard source.sampleRate > 0, source.channelCount > 0,
      let format = AVAudioFormat(standardFormatWithSampleRate: 16_000, channels: 1),
      let converter = AVAudioConverter(from: source, to: format),
      let output = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 4096)
    else { throw AudioIssue.format }
    self.converter = converter
    self.output = output
  }
  public func convert(_ buffer: AVAudioPCMBuffer?) throws -> [Float] {
    var next = buffer
    var samples = [Float]()
    if let buffer {
      guard buffer.format == converter.inputFormat else { throw AudioIssue.format }
      samples.reserveCapacity(
        Int(ceil(Double(buffer.frameLength) * 16000 / buffer.format.sampleRate)) + 32)
    }
    while true {
      var error: NSError?
      output.frameLength = 0
      let status = converter.convert(to: output, error: &error) { _, flag in
        guard let part = next else {
          flag.pointee = buffer == nil ? .endOfStream : .noDataNow
          return nil
        }
        next = nil
        flag.pointee = .haveData
        return part
      }
      guard status != .error, error == nil, let channel = output.floatChannelData?[0]
      else { throw AudioIssue.conversion }
      for i in 0..<Int(output.frameLength) {
        let x = channel[i]
        samples.append(x.isFinite ? min(1, max(-1, x)) : 0)
      }
      if status != .haveData || output.frameLength == 0 { return samples }
    }
  }
}

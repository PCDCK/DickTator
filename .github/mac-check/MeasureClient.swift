// Optional, developer-only FLEURS test. Use mac_client.py, which starts this
// helper with private pipes. Nothing is recorded or saved by the helper.
import Darwin
import Foundation

private struct Request: Decodable {
  let language: String
  let path: String
}

private struct ResultRow: Encodable {
  let original: String
  let translation: String
  let durationMs: Int
  let count: Int
  let invalid: Int
}

@main
struct MeasureClient {
  private static func measure(_ request: Request, assets: URL) throws -> ResultRow {
    let track = StudioTrack(name: "FLEURS", language: request.language)
    let config = StudioConfig(
      mode: "file", tracks: [track], translate: true, input: request.path)
    let session = try StudioSession(config, resources: assets)
    let deadline = ProcessInfo.processInfo.systemUptime + 90
    var state = try session.snapshot()
    while !state.done {
      guard ProcessInfo.processInfo.systemUptime < deadline else {
        throw StudioError("Timed out")
      }
      Thread.sleep(forTimeInterval: 0.004)
      state = try session.snapshot()
    }
    guard state.error.isEmpty else { throw StudioError("Import failed") }
    let cues = try session.cues()
    let invalid = cues.filter {
      $0.start < 0 || $0.start >= $0.end || $0.end > state.durationMs
    }.count
    return ResultRow(
      original: session.text(translated: false), translation: session.text(translated: true),
      durationMs: state.durationMs, count: cues.count, invalid: invalid)
  }

  static func main() {
    var input = stat()
    var output = stat()
    guard CommandLine.arguments.count == 2, fstat(STDIN_FILENO, &input) == 0,
      fstat(STDOUT_FILENO, &output) == 0,
      input.st_mode & S_IFMT == S_IFIFO, output.st_mode & S_IFMT == S_IFIFO
    else {
      fputs("Start with mac_client.py\n", stderr)
      exit(2)
    }
    let assets = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
    do {
      while let text = readLine() {
        let request = try JSONDecoder().decode(Request.self, from: Data(text.utf8))
        let row = try measure(request, assets: assets)
        var data = try JSONEncoder().encode(row)
        data.append(10)
        try FileHandle.standardOutput.write(contentsOf: data)
      }
    } catch {
      fputs("The test could not import this clip. Check the files and model directory.\n", stderr)
      exit(1)
    }
  }
}

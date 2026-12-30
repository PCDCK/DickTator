import Foundation

/// Opt-in integration test. Downloads the stable release to an isolated directory; never opens it.
@main
struct CheckUpdate {
  static func run(_ request: GitHubTransfer.Request) async -> UpdateState {
    await withCheckedContinuation { result in
      _ = GitHubTransfer(request) { state in
        switch state {
        case .checking, .downloading, .verifying: break
        default: result.resume(returning: state)
        }
      }.start()
    }
  }

  static func main() async {
    do { try await check() }
    catch {
      print("Release check failed", error as? UpdateError ?? .storage)
      exit(1)
    }
  }

  static func check() async throws {
    let dir = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: dir) }
    let check = await run(.check(current: "0.0"))
    if case .failed(let reason) = check { throw reason }
    guard case .available(let update) = check else { throw UpdateError.invalidRelease }
    print("Stable version", update.version, "size", update.size)
    guard await run(.check(current: update.version)) == .current else {
      throw UpdateError.invalidRelease
    }
    let result = await run(.download(update, folder: dir))
    if case .failed(let reason) = result { throw reason }
    guard case .ready(_, let file) = result else { throw UpdateError.integrity }
    try update.verify(file)
    print("Download and verification OK", update.sha256)
  }
}

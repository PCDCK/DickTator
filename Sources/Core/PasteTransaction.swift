import AppKit

/// Retains a fully materialised clipboard snapshot only until the recipient has handled Cmd+V.
public final class PasteTransaction {
  private let board: NSPasteboard
  private let original: [NSPasteboardItem]
  private var owned: Int?
  private let marker = NSPasteboard.PasteboardType("org.nspasteboard.TransientType")
  private let hidden = NSPasteboard.PasteboardType("org.nspasteboard.ConcealedType")

  public init?(_ text: String, board: NSPasteboard = .general) {
    self.board = board
    let initial = board.changeCount
    let items = board.pasteboardItems ?? []
    guard items.count <= 64, !items.isEmpty || (board.types ?? []).isEmpty else { return nil }
    var snapshot: [NSPasteboardItem] = []
    var remaining = 16 * 1024 * 1024
    for item in items {
      guard !item.types.isEmpty, !item.types.contains(hidden), !item.types.contains(marker) else {
        return nil
      }
      let copy = NSPasteboardItem()
      for type in item.types {
        guard !type.rawValue.lowercased().contains("promise"),
          let data = item.data(forType: type), data.count <= remaining,
          copy.setData(data, forType: type)
        else { return nil }
        remaining -= data.count
      }
      snapshot.append(copy)
    }
    original = snapshot
    let item = NSPasteboardItem()
    guard item.setString(text, forType: .string), item.setData(Data(), forType: marker),
      item.setData(Data(), forType: hidden), board.changeCount == initial
    else { return nil }
    let prepared = board.prepareForNewContents(with: .currentHostOnly)
    owned = prepared
    guard board.changeCount == prepared, board.writeObjects([item]) else {
      restore()
      return nil
    }
    owned = board.changeCount
    guard board.types?.contains(marker) == true, board.types?.contains(hidden) == true,
      board.string(forType: .string) == text
    else {
      owned = nil
      return nil
    }
  }
  public var active: Bool { owned == board.changeCount }
  public func restore() {
    guard let owned, InsertionPolicy.restore(owned: owned, current: board.changeCount) else {
      return
    }
    self.owned = nil
    let cleared = board.prepareForNewContents(with: .currentHostOnly)
    if !original.isEmpty && board.changeCount == cleared { board.writeObjects(original) }
  }
  deinit { restore() }
}

import AppKit

// The Finder icon positions in dmg-settings.py are in points from the top left.
let size = NSSize(width: 620, height: 360)
let destination = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let ink = NSColor(srgbRed: 0.13, green: 0.11, blue: 0.20, alpha: 1)
let pink = NSColor(srgbRed: 0.96, green: 0.24, blue: 0.47, alpha: 1)
let mint = NSColor(srgbRed: 0.02, green: 0.62, blue: 0.54, alpha: 1)

func centered(_ text: String, y: CGFloat, font: NSFont, color: NSColor) {
  let a: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: color]
  let bounds = text.size(withAttributes: a)
  text.draw(at: NSPoint(x: (size.width - bounds.width) / 2, y: y - bounds.height / 2),
            withAttributes: a)
}

func draw() {
  let rect = NSRect(origin: .zero, size: size)
  NSGradient(starting: NSColor(srgbRed: 1, green: 0.94, blue: 0.96, alpha: 1),
             ending: NSColor(srgbRed: 0.91, green: 0.98, blue: 0.97, alpha: 1))!
    .draw(in: rect, angle: -22)
  centered("DickTator", y: 306, font: .systemFont(ofSize: 32, weight: .bold), color: ink)
  for side: CGFloat in [-1, 1] {
    (side < 0 ? pink : mint).setFill()
    for (i, h) in [10, 23, 33, 17, 7].enumerated() {
      let x = 310 + side * (96 + CGFloat(i * 8))
      let bar = NSRect(x: x - 2, y: 306 - CGFloat(h) / 2, width: 4, height: CGFloat(h))
      NSBezierPath(roundedRect: bar, xRadius: 2, yRadius: 2).fill()
    }
  }
  let arrow = NSBezierPath()
  arrow.lineWidth = 6
  arrow.lineCapStyle = .round
  arrow.lineJoinStyle = .round
  arrow.move(to: NSPoint(x: 265, y: 195))
  arrow.line(to: NSPoint(x: 355, y: 195))
  arrow.move(to: NSPoint(x: 334, y: 216))
  arrow.line(to: NSPoint(x: 355, y: 195))
  arrow.line(to: NSPoint(x: 334, y: 174))
  pink.setStroke()
  arrow.stroke()
  centered("Перетащи DickTator в «Программы»", y: 65,
           font: .systemFont(ofSize: 18, weight: .semibold), color: ink)
  centered("Drag DickTator to Applications", y: 39,
           font: .systemFont(ofSize: 16), color: ink.withAlphaComponent(0.76))
}

for scale in 1...2 {
  let bitmap = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: Int(size.width) * scale, pixelsHigh: Int(size.height) * scale,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
  bitmap.size = size
  NSGraphicsContext.saveGraphicsState()
  NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
  draw()
  NSGraphicsContext.restoreGraphicsState()
  let filename = scale == 1 ? "Install.png" : "Install@2x.png"
  try bitmap.representation(using: .png, properties: [:])!
    .write(to: destination.appendingPathComponent(filename))
}

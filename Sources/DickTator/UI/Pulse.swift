import AppKit
import SwiftUI

enum PulseArt {
  // Load the bundled artwork directly, even when Launch Services still has the old thumbnail.
  static let icon: NSImage = {
    if let url = Bundle.main.url(forResource: "DickTator", withExtension: "icns"),
      let image = NSImage(contentsOf: url)
    {
      return image
    }
    return NSApp.applicationIconImage
  }()

  static let menu: NSImage = {
    let size = NSSize(width: 18, height: 18)
    let image = NSImage(size: size)
    for name in ["MenuTemplate", "MenuTemplate@2x"] {
      if let url = Bundle.main.url(forResource: name, withExtension: "png"),
        let data = try? Data(contentsOf: url), let rep = NSBitmapImageRep(data: data)
      {
        rep.size = size
        image.addRepresentation(rep)
      }
    }
    let glyph =
      image.representations.isEmpty
      ? NSImage(systemSymbolName: "mic.fill", accessibilityDescription: nil) ?? image : image
    glyph.isTemplate = true
    return glyph
  }()
}

extension Color {
  fileprivate init(rgb: Int) {
    self.init(
      .sRGB, red: Double((rgb >> 16) & 255) / 255,
      green: Double((rgb >> 8) & 255) / 255, blue: Double(rgb & 255) / 255)
  }
}

struct PulsePalette {
  let dark: Bool
  init(_ scheme: ColorScheme) { dark = scheme == .dark }
  // The icon's mint is too light for text against a light window.
  var accent: Color { Color(rgb: dark ? 0xFF8DA8 : 0xB51451) }
  var mint: Color { Color(rgb: dark ? 0x70FFDE : 0x006858) }
  var warning: Color { Color(rgb: dark ? 0xFFD08C : 0x934400) }
  var ink: Color { Color(rgb: dark ? 0xFCFAFF : 0x211933) }
  var secondary: Color { Color(rgb: dark ? 0xCBC6D9 : 0x60596F) }
  var surface: Color { Color(rgb: dark ? 0x201D2E : 0xFBFAFE) }
  var field: Color { Color(rgb: dark ? 0x151321 : 0xFFFFFF) }
  var onAccent: Color { Color(rgb: dark ? 0x211933 : 0xFFFFFF) }
  static let window = NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    return NSColor(PulsePalette(dark ? .dark : .light).surface)
  }
}

enum PulseStatus {
  case loading, permissions, ready, listening, processing, manual, verify, noSpeech, microphoneError,
    modelError

  var busy: Bool { self == .listening || self == .processing }
  var title: String {
    switch self {
    case .loading: return "Загружаю модель…"
    case .permissions: return "Нужны разрешения"
    case .ready: return "Готов к диктовке"
    case .listening: return "Слушаю"
    case .processing: return "Обрабатываю…"
    case .manual: return "Текст готов"
    case .verify: return "Проверь вставку"
    case .noSpeech: return "Не слышу речи"
    case .microphoneError: return "Проверь микрофон"
    case .modelError: return "Не удалось загрузить модель"
    }
  }
  func color(_ palette: PulsePalette) -> Color {
    switch self {
    case .permissions, .verify, .noSpeech, .microphoneError, .modelError: return palette.warning
    case .ready, .manual: return palette.mint
    case .listening, .processing: return palette.accent
    case .loading: return palette.secondary
    }
  }
}

struct PulseButton: ButtonStyle {
  var primary = false
  var compact = false
  @State private var hovering = false

  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .modifier(
        PulseButtonFace(
          primary: primary, compact: compact, pressed: configuration.isPressed, hovering: hovering)
      )
      .onHover { hovering = $0 }
  }
}

struct PulseButtonFace: ViewModifier {
  let primary: Bool
  let compact: Bool
  let pressed: Bool
  let hovering: Bool
  @Environment(\.colorScheme) private var scheme
  @Environment(\.isEnabled) private var enabled
  @Environment(\.colorSchemeContrast) private var contrast

  func body(content: Content) -> some View {
    let palette = PulsePalette(scheme)
    let shape = RoundedRectangle(cornerRadius: compact ? 7 : 9, style: .continuous)
    let strength = (pressed ? 0.17 : hovering ? 0.12 : 0.065) * (palette.dark ? 0.66 : 1)
    return
      content
      .font(.system(size: compact ? 12 : 13, weight: .semibold))
      .lineLimit(1)
      .padding(.horizontal, compact ? 10 : 14)
      .frame(minWidth: compact ? 0 : 104, minHeight: compact ? 26 : primary ? 34 : 30)
      .foregroundStyle(enabled ? (primary ? palette.onAccent : palette.accent) : palette.secondary)
      .background {
        if enabled {
          shape.fill(primary ? palette.accent : palette.accent.opacity(strength))
          if primary && (pressed || hovering) {
            shape.fill((palette.dark ? Color.white : Color.black).opacity(pressed ? 0.19 : 0.09))
          }
        } else {
          shape.fill(palette.secondary.opacity(0.13))
        }
      }
      .overlay {
        if contrast == .increased || (!primary && enabled) {
          shape.strokeBorder(
            enabled ? palette.accent : palette.secondary,
            lineWidth: contrast == .increased ? 2 : 1
          )
          .opacity(contrast == .increased || hovering ? 1 : 0.45)
        }
      }
      .contentShape(shape)
  }
}

// A scaled-down version of the straight Pulse microphone flanked by its three sound bars.
// The newest sample sits next to the mic. The two older samples move outwards.
struct PulseWave: View {
  let levels: [Float]
  @Environment(\.colorScheme) private var scheme
  @Environment(\.accessibilityReduceMotion) private var reducedMotion

  var body: some View {
    let palette = PulsePalette(scheme)
    HStack(spacing: 5) {
      bars(palette.mint).scaleEffect(x: -1, y: 1)
      ZStack(alignment: .top) {
        UnevenRoundedRectangle(topLeadingRadius: 6, topTrailingRadius: 6)
          .fill(
            LinearGradient(
              colors: [Color(rgb: 0xFFAFA9), Color(rgb: 0xFF3F81)],
              startPoint: .top, endPoint: .bottom))
        VStack(spacing: 2) {
          HStack(spacing: 1) {
            ForEach([2, 4, 6, 3, 1], id: \.self) { h in
              Capsule().frame(width: 1, height: CGFloat(h))
            }
          }
          Rectangle().frame(height: 1)
          Circle().fill(Color(rgb: 0x70FFDE)).frame(width: 3, height: 3)
            .overlay(Circle().strokeBorder(Color(rgb: 0x211933), lineWidth: 0.8))
        }.foregroundStyle(Color(rgb: 0x211933)).padding(.top, 3)
      }.frame(width: 12, height: 22)
      bars(palette.mint)
    }
    .animation(reducedMotion ? nil : .linear(duration: 0.075), value: levels)
    .accessibilityHidden(true)
  }

  private func bars(_ color: Color) -> some View {
    HStack(spacing: 2) {
      ForEach(0..<3, id: \.self) { i in
        let strength = CGFloat(levels[i])
        Capsule().fill(color)
          .frame(width: 3, height: 3 + CGFloat(2 - i) + strength * CGFloat(17 - 3 * i))
      }
    }.frame(height: 22)
  }
}

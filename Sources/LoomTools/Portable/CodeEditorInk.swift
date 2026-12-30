import Foundation
import LoomCompiler
import LoomCore
import LoomUI

struct CodeEditorInk: Equatable {
    let isDark: Bool

    func color(_ tint: EditorTint, alpha: Double = 1) -> String {
        switch tint {
        case .teal: return Self.hex(isDark ? 0x40C8E0 : 0x30B0C7, alpha: alpha)
        case .purple: return Self.hex(isDark ? 0xBF5AF2 : 0xAF52DE, alpha: alpha)
        case .blue: return Self.hex(isDark ? 0x0A84FF : 0x007AFF, alpha: alpha)
        case .orange: return Self.hex(isDark ? 0xFF9F0A : 0xFF9500, alpha: alpha)
        case .green: return Self.hex(isDark ? 0x30D158 : 0x34C759, alpha: alpha)
        case .pink: return Self.hex(isDark ? 0xFF375F : 0xFF2D55, alpha: alpha)
        case .indigo: return Self.hex(isDark ? 0x5E5CE6 : 0x5856D6, alpha: alpha)
        case .red: return Self.hex(isDark ? 0xFF453A : 0xFF3B30, alpha: alpha)
        case .brown: return Self.hex(isDark ? 0xAC8E68 : 0xA2845E, alpha: alpha)
        case .secondary: return Self.hex(EditorDesignPalette.secondary(dark: isDark), alpha: alpha)
        case let .custom(red, green, blue): return Self.hex(red: Double(red), green: Double(green), blue: Double(blue), alpha: alpha)
        }
    }

    func badge(_ text: String, _ tint: EditorTint, _ style: EditorBadgeStyle = .solid) -> Value {
        ["text": .string(text), "color": .string(style.whiteText ? "#FFFFFF" : color(tint)),
         "plate": .string(style.whitePlate ? Self.hex(0xFFFFFF, alpha: Double(style.plate)) : color(tint, alpha: Double(style.plate))),
         "edge": .string(style.border.map { color(tint, alpha: Double($0)) } ?? "#00000000")]
    }

    func spans(_ runs: [EditorTextRun], size: Double) -> Value {
        .list(runs.filter { !$0.text.isEmpty }.map { run in
            let ink: String
            switch run.ink {
            case .primary: ink = Self.hex(EditorDesignPalette.text(dark: isDark))
            case .secondary: ink = Self.hex(EditorDesignPalette.secondary(dark: isDark))
            case .tertiary: ink = Self.hex(EditorDesignPalette.muted(dark: isDark))
            case .accent: ink = Self.hex(EditorDesignPalette.accent(dark: isDark))
            }
            return ["text": .string(run.text), "size": .double(size), "mono": .bool(run.face != .plain), "weight": .string(run.face == .strongCode ? "semibold" : "regular"),
                    "color": .string(ink), "underline": .bool(run.underlined)]
        })
    }

    func theme() -> LoomTheme {
        var colors = EditorDesignPalette.chromeColors(dark: isDark)
        colors["swatchBorder"] = isDark ? .init(0xFFFFFF, alpha: 0.35) : .init(0x000000, alpha: 0.22)
        return LoomTheme(colors: colors.mapValues(Self.color), isDark: isDark)
    }

    static func color(_ value: EditorDesignPalette.ColorValue) -> LoomColor {
        func part(_ shift: UInt32) -> CGFloat { CGFloat(value.hex >> shift & 255) / 255 }
        return LoomColor(red: part(16), green: part(8), blue: part(0), alpha: CGFloat(value.alpha))
    }

    static func hex(_ value: EditorDesignPalette.ColorValue, alpha: Double = 1) -> String { hex(value.hex, alpha: value.alpha * alpha) }

    static func hex(_ hex: UInt32, alpha: Double = 1) -> String {
        let bytes = [hex >> 16 & 255, hex >> 8 & 255, hex & 255] + (alpha >= 1 ? [] : [UInt32((alpha * 255).rounded())])
        return "#" + bytes.map { ($0 < 16 ? "0" : "") + String($0, radix: 16, uppercase: true) }.joined()
    }

    static func hex(red: Double, green: Double, blue: Double, alpha: Double = 1) -> String {
        func byte(_ part: Double) -> UInt32 { UInt32((min(1, max(0, part)) * 255).rounded()) }
        return hex(byte(red) << 16 | byte(green) << 8 | byte(blue), alpha: alpha)
    }
}

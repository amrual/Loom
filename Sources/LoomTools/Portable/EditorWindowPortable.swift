import CLoomBridge
import LoomBridge
import Foundation
import LoomCore

extension Value {
    var literal: String {
        let input = LoomRustPacket(self).bytes
        let bytes = try? loom_code_literal(UInt64(Int.max), input, input.count).bytes()
        return String(decoding: bytes ?? [], as: UTF8.self)
    }
}

public enum EditorDesignPalette {
    public struct ColorValue: Equatable, Sendable, Decodable {
        public let hex: UInt32
        public let alpha: Double

        public init(_ hex: UInt32, alpha: Double = 1) {
            self.hex = hex
            self.alpha = alpha
        }
    }

    private static let dayChrome = chrome(false)
    private static let nightChrome = chrome(true)

    private static func chrome(_ dark: Bool) -> [String: ColorValue] {
        guard let bytes = try? loom_code_chrome(dark).bytes() else { return [:] }
        return (try? JSONDecoder().decode([String: ColorValue].self, from: Data(bytes))) ?? [:]
    }

    private static func color(_ name: String, _ dark: Bool) -> ColorValue { chromeColors(dark: dark)[name] ?? ColorValue(0) }

    public static func editorBackground(dark: Bool) -> ColorValue { color("editorBg", dark) }
    public static func gutterBackground(dark: Bool) -> ColorValue { color("gutter", dark) }
    public static func canvasBackground(dark: Bool) -> ColorValue { color("groupedBackground", dark) }
    public static func surface(dark: Bool) -> ColorValue { color("surface", dark) }
    public static func separator(dark: Bool) -> ColorValue { color("separator", dark) }
    public static func accent(dark: Bool) -> ColorValue { color("accent", dark) }
    public static func text(dark: Bool) -> ColorValue { color("text", dark) }
    public static func secondary(dark: Bool) -> ColorValue { color("secondary", dark) }
    public static func muted(dark: Bool) -> ColorValue { color("muted", dark) }
    public static func currentLine(dark: Bool) -> ColorValue { color("currentLine", dark) }
    public static func bracketFill(dark: Bool) -> ColorValue { color("bracketFill", dark) }
    public static func bracketBorder(dark: Bool) -> ColorValue { color("bracketBorder", dark) }
    public static func error(dark: Bool) -> ColorValue { color("red", dark) }
    public static func warning(dark: Bool) -> ColorValue { color("orange", dark) }

    public static func chromeColors(dark: Bool) -> [String: ColorValue] { dark ? nightChrome : dayChrome }

    public static func parseHex(_ string: String) -> ColorValue? {
        ColorRef.hexRGBA(string).map { ColorValue($0 >> 8, alpha: Double($0 & 255) / 255) }
    }

    public static func formatHex(red: Double, green: Double, blue: Double, alpha: Double = 1) -> String {
        let bytes = try? loom_code_format_hex(red, green, blue, alpha).bytes()
        return String(decoding: bytes ?? [], as: UTF8.self)
    }
}

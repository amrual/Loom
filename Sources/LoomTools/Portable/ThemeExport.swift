import Foundation
import LoomCore
import LoomUI

enum LoomThemeArtifact {
    struct Decoded: Decodable {
        struct Font: Decodable {
            let size: CGFloat
            let weight: String
        }

        let name: String
        let colors: [String: UInt32]
        let fonts: [String: Font]?
        let isDark: Bool
    }

    static func hex(_ p: [CGFloat]) -> String? {
        guard p.count >= 3 else { return nil }
        let a = p.count > 3 ? p[3] : 1
        return String(format: "#%02x%02x%02x%02x", Int(round(p[0] * 255)), Int(round(p[1] * 255)), Int(round(p[2] * 255)), Int(round(a * 255)))
    }

    static func exported(colors: [String: String], fontSizes: [String: (CGFloat, String)], isDark: Bool) -> [String: Any] {
        var fonts: [String: [Any]] = [:]
        for (name, font) in fontSizes { fonts[name] = [Double(font.0), font.1] }
        return ["colors": colors, "fonts": fonts, "isDark": isDark]
    }

    static func export(_ themes: [(name: String, payload: [String: Any])], to directory: URL, imageNames: [String], png: ((String) -> Data?)?) {
        let request: [String: Any] = ["directory": directory.path, "themes": themes.map { [$0.name, $0.payload] as [Any] }, "images": imageNames]
        guard JSONSerialization.isValidJSONObject(request), let reply = try? LoomToolRequest.run("themeExport", request),
              String(decoding: reply, as: UTF8.self) == "true", let png else { return }
        for name in imageNames {
            guard let data = png(name) else { continue }
            try? data.write(to: directory.appendingPathComponent("images/\(name).png"), options: .atomic)
        }
    }

    static func themes(in directory: URL) -> [(name: String, theme: LoomTheme)] {
        read(["directory": directory.path]).map { ($0.name, LoomTheme($0)) }
    }

    static func read(_ request: [String: Any]) -> [Decoded] {
        guard JSONSerialization.isValidJSONObject(request), let reply = try? LoomToolRequest.run("themes", request) else { return [] }
        return (try? JSONDecoder().decode([Decoded].self, from: reply)) ?? []
    }
}

extension LoomTheme {
    public init?(exported: [String: Any]) {
        guard let decoded = LoomThemeArtifact.read(["exported": exported]).first else { return nil }
        self.init(decoded)
    }

    fileprivate init(_ decoded: LoomThemeArtifact.Decoded) {
        var colors = decoded.colors.mapValues { LoomTheme.rgb($0 >> 8, CGFloat($0 & 0xff) / 255) }
        for (name, color) in LoomTheme.systemColors(dark: decoded.isDark) where colors[name] == nil { colors[name] = color }
        self.init(colors: colors, fontSizes: decoded.fonts?.mapValues { ($0.size, $0.weight) }, isDark: decoded.isDark)
    }
}

import Foundation

public enum LoomThemeFonts {
    public enum Source: Equatable {
        case digits, monospaced, host, family
    }

    private static func ask(_ op: String, _ args: [Value] = []) -> LoomRustReader? {
        loomPageAsk([.string("themeFonts"), .string(op)] + args)
    }

    public static let styles: [String: (CGFloat, String)] = {
        guard var reader = ask("styles"), let count = reader.count() else { return [:] }
        var out: [String: (CGFloat, String)] = [:]
        for _ in 0..<count {
            if let name = reader.text(), let size = reader.double(), let weight = reader.text() { out[name] = (CGFloat(size), weight) }
        }
        return out
    }()

    public static func style(for spec: FontSpec, in styles: [String: (CGFloat, String)]) -> (size: CGFloat, weight: String) {
        let entries: [Value] = styles.map { .list([.string($0.key), .double(Double($0.value.0)), .string($0.value.1)]) }
        guard var reader = ask("style", [spec.style.map(Value.string) ?? .null, spec.size.map { .double(Double($0)) } ?? .null, spec.weight.map(Value.string) ?? .null, .list(entries)]),
              let size = reader.double(), let weight = reader.text() else { return (13, "regular") }
        return (CGFloat(size), weight)
    }

    public static func source(of spec: FontSpec) -> Source {
        var reader = ask("source", [.bool(spec.digits == true), .bool(spec.monospaced == true), spec.designName.map(Value.string) ?? .null])
        let kinds: [Source] = [.digits, .monospaced, .host, .family]
        return reader?.byte().flatMap { Int($0) < kinds.count ? kinds[Int($0)] : nil } ?? .family
    }

    public static func design(of spec: FontSpec) -> String? {
        guard var reader = ask("design", [spec.designName.map(Value.string) ?? .null]), reader.byte() == 1 else { return nil }
        return reader.text()
    }

    public static func native<Font>(for spec: FontSpec, in fonts: [String: Font], size: (Font) -> CGFloat) -> Font? {
        let entries: [Value] = fonts.map { .list([.string($0.key), .double(Double(size($0.value)))]) }
        guard var reader = ask("native", [spec.style.map(Value.string) ?? .null, .bool(spec.digits == true), .bool(spec.monospaced == true), spec.designName.map(Value.string) ?? .null, .int(Int(spec.featureSet)), spec.weight.map(Value.string) ?? .null, spec.size.map { .double(Double($0)) } ?? .null, .list(entries)]),
              reader.byte() == 1, let key = reader.text() else { return nil }
        return fonts[key]
    }

    package static func table(
        _ sizes: LoomThemeIdentity.FontSizes, own: [String: FontSpec],
        _ font: (Source, _ size: CGFloat, LoomFontWeight) -> FontSpec?
    ) -> Value {
        func family(_ spec: FontSpec) -> Value { .string(spec.family ?? design(of: spec) ?? (source(of: spec) == .monospaced ? "monospaced" : "")) }
        func row(_ name: String, _ spec: FontSpec) -> [Value] {
            let style = style(for: spec, in: sizes)
            return [
                .string(name), .double(Double(style.size)), .int(Int(LoomFontWeight(named: style.weight).number)),
                family(spec), .bool(spec.digits == true), .string(spec.features ?? ""),
            ]
        }
        let isStandard = LoomThemeIdentity.sameSizes(sizes, styles)
        let plain = isStandard ? [] : (sizes.isEmpty ? [""] : sizes.keys.sorted()).flatMap { row($0, FontSpec(style: $0)) }
        let size = style(for: FontSpec(), in: sizes).size
        let families = [Source.family, .host].map { source -> [Value] in
            let fonts = LoomFontWeight.names.map { font(source, size, LoomFontWeight(named: $0)) }
            return fonts.contains { $0 != nil } ? fonts.map { family($0 ?? FontSpec()) } : []
        }
        let parts = [plain, own.sorted { $0.key < $1.key }.flatMap(row)] + families
        return parts.contains { !$0.isEmpty } ? .list(parts.map(Value.list)) : .null
    }

    public static func isFixedPitch(_ name: String) -> Bool {
        var reader = ask("isFixedPitch", [.string(name)])
        return reader?.byte() == 1
    }

    public static func faceName<Weight: Comparable>(_ family: String, styles: [(Weight, String)], weight: Weight, italic: Bool) -> String {
        let items: [Value] = styles.map { .list([.bool($0.0 <= weight), .string($0.1)]) }
        var reader = ask("faceName", [.string(family), .list(items), .bool(italic)])
        return reader?.text() ?? family
    }
}

public enum LoomThemeIdentity {
    public typealias FontSizes = [String: (CGFloat, String)]

    public static func hash<Color, Font: Hashable, Filter: Hashable, Family: Hashable>(
        colors: [String: Color], fontSizes: FontSizes, nativeFonts: [String: Font], isDark: Bool, filter: Filter?,
        family: Family?, components: (Color) -> (count: Int, values: [CGFloat])
    ) -> Int {
        var hasher = Hasher()
        hasher.combine(unordered(colors) { color, hasher in
            let (count, values) = components(color)
            hasher.combine(count)
            for value in values { hasher.combine(value) }
        })
        hasher.combine(unordered(fontSizes) { font, hasher in
            hasher.combine(font.0)
            hasher.combine(font.1)
        })
        hasher.combine(nativeFonts)
        hasher.combine(isDark)
        hasher.combine(filter)
        hasher.combine(family)
        return hasher.finalize()
    }

    public static func sameSizes(_ a: FontSizes, _ b: FontSizes) -> Bool {
        a.count == b.count && a.allSatisfy { key, value in b[key].map { $0 == value } ?? false }
    }

    private static func unordered<Item>(_ values: [String: Item], _ combine: (Item, inout Hasher) -> Void) -> Int {
        values.reduce(0) { sum, entry in
            var hasher = Hasher()
            hasher.combine(entry.key)
            combine(entry.value, &hasher)
            return sum &+ hasher.finalize()
        }
    }
}

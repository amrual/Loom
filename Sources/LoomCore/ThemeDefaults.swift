public enum LoomThemeDefaults {
    public static let systemNames = ["systemBlue": "blue", "systemTeal": "teal", "systemOrange": "orange", "systemYellow": "yellow"]

    public static func colors(dark: Bool) -> [String: UInt32] {
        guard let bytes = ColorRef.answer(["defaults", .bool(dark)]) else { return [:] }
        var reader = LoomRustReader(bytes)
        var colors: [String: UInt32] = [:]
        guard let count = reader.count() else { return [:] }
        colors.reserveCapacity(count)
        for _ in 0 ..< count {
            guard let name = reader.text(), let rgba = reader.integer(4) else { break }
            colors[name] = UInt32(rgba)
        }
        return colors
    }
}

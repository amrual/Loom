import Foundation

public struct LoomMenuEntry {
    public var title: String, enabled: Bool, separator: Bool, key: String
    public var submenu: [LoomMenuEntry], data: Value, id = Value.null, menuHeightLimit: CGFloat?
    public var hovers: Bool, source: AnyObject?, inert = false, picksWithSubmenu = false
    public var loadSubmenu: ((@escaping ([LoomMenuEntry]) -> Void) -> Void)?

    public init(title: String, enabled: Bool = true, separator: Bool = false, key: String = "", submenu: [LoomMenuEntry] = [], data: Value = .null, hovers: Bool = false, source: AnyObject? = nil, loadSubmenu: ((@escaping ([LoomMenuEntry]) -> Void) -> Void)? = nil) {
        (self.title, self.enabled, self.separator, self.key) = (title, enabled, separator, key)
        (self.submenu, self.data, self.hovers, self.source, self.loadSubmenu) = (submenu, data, hovers, source, loadSubmenu)
    }

    package var menuFlags: UInt8 {
        var bits: UInt8 = separator ? 1 : 0
        if inert { bits |= 2 }
        if enabled { bits |= 4 }
        if hasSubmenu { bits |= 8 }
        if picksWithSubmenu { bits |= 16 }
        if hovers { bits |= 32 }
        return bits
    }

    public var selectable: Bool { !separator && !inert }

    public var hasSubmenu: Bool { !submenu.isEmpty || loadSubmenu != nil }

    public static func purify(_ entries: [LoomMenuEntry]) -> [LoomMenuEntry] {
        var kept: [LoomMenuEntry] = []
        for var entry in entries {
            if entry.separator && (kept.last?.separator ?? true) { continue }
            if !entry.submenu.isEmpty { entry.submenu = purify(entry.submenu) }
            kept.append(entry)
        }
        if kept.last?.separator == true { kept.removeLast() }
        return kept
    }
}

public enum LoomMenuNavigation {
    package struct ReturnKey {
        package let prefix: String
        package init(control: Bool, option: Bool, shift: Bool, command: Bool) {
            prefix = (control ? "⌃" : "") + (option ? "⌥" : "") + (shift ? "⇧" : "") + (command ? "⌘" : "")
        }
        package init(_ flags: LoomModifierFlags) {
            self.init(control: flags.contains(.control), option: flags.contains(.option), shift: flags.contains(.shift), command: flags.contains(.command))
        }
        package func label(for key: String) -> String? { key == "\r" ? prefix + "↩" : key == "\u{3}" ? prefix + "⌤" : nil }
    }

    package static func shortcut(_ characters: String, code: UInt16, command: Bool) -> String? {
        guard command else { return nil }
        if let first = characters.unicodeScalars.first?.value, (33...126).contains(first) { return characters.utf8.count == 1 ? ["s": "⌘S", "c": "⌘C", "e": "⌘E", "r": "⌘R"][characters.lowercased()] : nil }
        return [1: "⌘S", 8: "⌘C", 14: "⌘E", 15: "⌘R"][code]
    }
    package static func typed(_ characters: String) -> String {
        let scalars = characters.unicodeScalars, isWord: (Unicode.Scalar) -> Bool = { $0.properties.isAlphabetic || $0.properties.numericType != nil }
        guard let start = scalars.firstIndex(where: isWord), let last = scalars.lastIndex(where: isWord) else { return "" }
        return String(scalars[start...last])
    }
}

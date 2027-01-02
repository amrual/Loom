import Foundation
import LoomCore

enum LoomPluginHostPlan {
    static func keyName(keyCode: UInt16, charactersIgnoringModifiers: String?) -> String {
        keyCode == 48 ? "tab" : LoomKeyNames.navigation(keyCode) ?? (charactersIgnoringModifiers ?? "").lowercased()
    }

    static func orderedByRenderOrder<T>(_ items: [T], order: (T) -> Int) -> [T] {
        guard items.count > 1, items.contains(where: { order($0) != 100 }) else {
            return items
        }
        return items
            .enumerated()
            .sorted { (order($0.element), $0.offset) < (order($1.element), $1.offset) }
            .map(\.element)
    }
}

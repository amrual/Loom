import CLoomBridge
import Foundation
import LoomCore

public struct LoomInputToken: Equatable {
    public var id: Int64
    public var title: String

    public init(id: Int64, title: String) {
        self.id = id
        self.title = title
    }

    static func list(_ value: Value) -> [LoomInputToken] {
        LoomTokenFlow.read(value).map { LoomInputToken(id: Int64($0.id), title: $0.title) }
    }
}

struct LoomTokenChange: Equatable {
    let added: [LoomInputToken]
    let removed: [LoomInputToken]
    let rearranged: Bool

    init(from old: [LoomInputToken], to list: [LoomInputToken]) {
        let count = old.count + list.count
        var indices = [Int64](repeating: 0, count: count)
        let diff = loom_token_changes(old.map(\.id), old.count, list.map(\.id), list.count, list.starts(with: old), &indices, count)
        added = indices.prefix(diff.added).map { list[Int($0)] }
        removed = indices.dropFirst(diff.added).prefix(diff.removed).map { old[Int($0)] }
        rearranged = diff.rearranged
    }
}

struct LoomTokenFieldState {
    enum TextChange: UInt8 { case none, show, report }

    private(set) var tokens: [LoomInputToken] = []
    private var failed: [Int64] = []
    private var text = ""

    mutating func typed(_ text: String) -> Bool {
        guard text != self.text else { return false }
        self.text = text
        return true
    }

    mutating func removed(leaving list: [LoomInputToken]) -> [LoomInputToken] {
        let gone = LoomTokenChange(from: tokens, to: list).removed
        tokens = list
        return gone
    }

    mutating func update(tokens value: Value) -> [LoomInputToken]? {
        let list = LoomInputToken.list(value)
        guard list != tokens else { return nil }
        tokens = list
        return list
    }

    mutating func update(failed value: Value) -> [Int64]? {
        let failed = (value.asList ?? []).compactMap { $0.asInt.map(Int64.init) }
        guard failed != self.failed else { return nil }
        self.failed = failed
        return failed
    }

    mutating func update(text: String, shown: String) -> TextChange {
        TextChange(rawValue: loom_token_text(typed(text), text == shown)) ?? .none
    }
}

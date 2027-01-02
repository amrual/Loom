import LoomCore

extension LoomChildDocumentPolicy {
    static func trust(_ requested: LoomTrust, parent: LoomTrust) -> LoomTrust {
        min(requested, parent)
    }

    static func initialState(_ defaults: [String: Value], state: Value) -> [String: Value] {
        var initial = defaults
        if case let .record(fields) = state {
            for (name, value) in fields { initial[name] = value }
        }
        return initial
    }
}

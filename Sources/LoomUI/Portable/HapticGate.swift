import LoomCore

public enum LoomHapticKind: String, CaseIterable {
    case generic
    case alignment
    case levelChange

    public init(name: String?) {
        self = name.flatMap(LoomHapticKind.init(rawValue:)) ?? .generic
    }
}

public enum LoomHapticTiming: String {
    case now
    case drawCompleted
}

public protocol LoomHapticPerformer: AnyObject {
    func perform(_ kind: LoomHapticKind, timing: LoomHapticTiming)
}

public struct LoomHapticBudget: Equatable {
    public var actionSeconds: Double?
    public var callsPerAction: Int
    public var tapsPerSecond: Int
    public var patternTaps: Int
    public var patternSeconds: Double
    public var minimumGapSeconds: Double = 0.02

    public static let plugin = LoomHapticBudget(actionSeconds: 2, callsPerAction: 4, tapsPerSecond: 8, patternTaps: 8, patternSeconds: 1)
    public static let app = LoomHapticBudget(actionSeconds: nil, callsPerAction: .max, tapsPerSecond: 30, patternTaps: 16, patternSeconds: 2)

    public static func of(_ trust: LoomTrust) -> LoomHapticBudget {
        trust == .app ? .app : .plugin
    }
}

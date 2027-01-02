public enum LoomStrokeCap: Int, Sendable {
    case butt, round, square

    public init(named name: String) {
        switch name {
        case "round": self = .round
        case "square": self = .square
        default: self = .butt
        }
    }
}

public enum LoomStrokeJoin: Int, Sendable {
    case miter, round, bevel

    public init(named name: String) {
        switch name {
        case "round": self = .round
        case "bevel": self = .bevel
        default: self = .miter
        }
    }
}

public struct LoomVectorLayerKey: Hashable {
}

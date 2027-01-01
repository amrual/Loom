import Foundation

public struct LoomEventPhase: OptionSet, Hashable, Sendable {
    public let rawValue: UInt
    public init(rawValue: UInt) { self.rawValue = rawValue }

    public static let began = LoomEventPhase(rawValue: 0x1)
    public static let stationary = LoomEventPhase(rawValue: 0x2)
    public static let changed = LoomEventPhase(rawValue: 0x4)
    public static let ended = LoomEventPhase(rawValue: 0x8)
    public static let cancelled = LoomEventPhase(rawValue: 0x10)
    public static let mayBegin = LoomEventPhase(rawValue: 0x20)
}

public struct LoomModifierFlags: OptionSet, Hashable, Sendable {
    public let rawValue: UInt
    public init(rawValue: UInt) { self.rawValue = rawValue }

    public static let capsLock = LoomModifierFlags(rawValue: 1 << 16)
    public static let shift = LoomModifierFlags(rawValue: 1 << 17)
    public static let control = LoomModifierFlags(rawValue: 1 << 18)
    public static let option = LoomModifierFlags(rawValue: 1 << 19)
    public static let command = LoomModifierFlags(rawValue: 1 << 20)
    public static let numericPad = LoomModifierFlags(rawValue: 1 << 21)
    public static let function = LoomModifierFlags(rawValue: 1 << 23)

    public var names: Value {
        var list: [Value] = []
        if contains(.shift) { list.append("shift") }
        if contains(.command) { list.append("cmd") }
        if contains(.option) { list.append("option") }
        if contains(.control) { list.append("ctrl") }
        return .list(list)
    }
}

package struct LoomPinchEvent {
    package enum Kind {
        case magnify
        case rotate
    }

    package let kind: Kind
    package let location: CGPoint
    package let phase: LoomEventPhase
    package let amount: CGFloat

    package init(kind: Kind, location: CGPoint, phase: LoomEventPhase, amount: CGFloat) {
        self.kind = kind
        self.location = location
        self.phase = phase
        self.amount = amount
    }
}

public protocol LoomEventMonitor: AnyObject {
    func cancel()
}

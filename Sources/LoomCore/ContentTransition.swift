import Foundation
import LoomCoreAnimation

public struct LoomContentTransition: Hashable {
    public let move: LoomSwapMove
    public let duration: Double
    public let easesOut: Bool

    init(_ move: LoomSwapMove, _ duration: Double, easesOut: Bool = true) {
        self.move = move
        self.duration = duration
        self.easesOut = easesOut
    }

    public static func text(_ name: String, from old: String, to new: String, reducesMotion: Bool) -> LoomContentTransition? {
        guard !name.isEmpty, old != new else { return nil }
        switch name {
        case "pushNumeric":
            guard !reducesMotion, let from = number(old), let to = number(new), from != to else { return nil }
            return LoomContentTransition(.push(from: to > from ? .bottom : .top), 0.2)
        case "stream": return reducesMotion ? nil : LoomContentTransition(.fade, 0.14)
        case "push", "pushDown": return LoomContentTransition(.push(from: .bottom), 0.22)
        case "pushUp": return LoomContentTransition(.push(from: .top), 0.22)
        default: return LoomContentTransition(.fade, 0.22)
        }
    }

    public static func container(_ name: String, animation: Double, rightToLeft: Bool) -> LoomContentTransition {
        let seconds = animation > 0 ? animation : 0.18
        switch name {
        case "pushFromLeft": return LoomContentTransition(.push(from: rightToLeft ? .right : .left), seconds)
        case "pushFromRight": return LoomContentTransition(.push(from: rightToLeft ? .left : .right), seconds)
        case "moveInFromTop": return LoomContentTransition(.moveIn(from: .bottom), seconds)
        case "flipOrFade": return LoomContentTransition(.fade, 0.2)
        default: return LoomContentTransition(.fade, seconds, easesOut: name != "fadeWithDefaultTiming")
        }
    }

    public func progress(at elapsed: Double) -> Double {
        LoomAnimationTiming(kind: .timing(easesOut ? "easeOut" : "linear"), duration: duration, delay: 0).progress(at: elapsed)
    }

    private static func number(_ string: String) -> Double? {
        let text = string.trimmingCharacters(in: .whitespacesAndNewlines)
        var value = 0.0, found = false
        for scalar in text.unicodeScalars where scalar.properties.numericType == .decimal {
            value = value * 10 + (scalar.properties.numericValue ?? 0)
            found = true
        }
        guard found else { return nil }
        let sign = text.unicodeScalars.first { $0.properties.generalCategory != .format }
        return sign == "-" || sign == "\u{2212}" ? -value : value
    }
}

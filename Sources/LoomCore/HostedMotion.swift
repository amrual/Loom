import Foundation
import CLoomBridge
import LoomBridge
import LoomGeometry

package struct LoomNativeMotion: StylePart {
    static let defaults = LoomNativeMotion()
    package static let appearKeys = ["loom.appear", "loom.appearSlide", "loom.appearOpacity"]
    package static let exitKeys = ["loom.retireScale", "loom.retireSlide", "loom.retire"]
    static let property = UInt64(0x3fff)

    package fileprivate(set) var enter: [LoomSlotTrack] = [], move: LoomCurve?, level: Double?, exit: [UInt64]?
    fileprivate var plainGlide: LoomCurve?, growsFromPivot = false
    package var glide: LoomCurve? { plainGlide ?? move }

    private func asked(_ isEntering: Bool) -> [LoomSlotTrack] {
        guard let exit, var reader = LoomRustReader.observe(exit[0], [.string("hostedExit"), .int(Int(truncatingIfNeeded: exit[1])), .bool(isEntering)]) else { return [] }
        return reader.items { LoomSlotTrack(&$0) } ?? []
    }

    package func tracks(leaves: Bool = false, isEntering: Bool = false, size: CGSize, anchor: CGPoint, flipped: Bool, from model: LoomTransform3D, opacity: Double, springPivot: () -> CGPoint? = { nil }) -> [(key: String, track: LoomLayerTrack)] {
        let keys = leaves ? Self.exitKeys : Self.appearKeys, pivot = growsFromPivot && !leaves ? springPivot() : nil
        return (leaves ? asked(isEntering) : enter).flatMap { track -> [(key: String, track: LoomLayerTrack)] in
            guard track.kind == 6 else { return [(keys[2], LoomLayerTrack(track, "opacity", stays: leaves) { .number($0[0] * opacity) })] }
            let scales = track.values.contains { $0[0] != 1 }, slides = track.values.contains { $0[12] != 0 || $0[13] != 0 }
            return (scales ? [(keys[0], LoomLayerTrack(track, "transform", stays: leaves) { .transform(model.concatenating(Self.scaledTransform($0[0], size: size, anchor: anchor, pivot: pivot))) })] : [])
                + (slides ? [(leaves || scales ? keys[1] : keys[0], LoomLayerTrack(track, "position", isAdditive: true, stays: leaves) { .point(CGPoint(x: $0[12], y: flipped ? $0[13] : -$0[13])) })] : [])
        }
    }

    package static func scaledTransform(_ factor: CGFloat, size: CGSize, anchor: CGPoint, pivot: CGPoint?) -> LoomTransform3D {
        let pivot = pivot ?? CGPoint(x: size.width * 0.5, y: size.height * 0.5)
        return .scale(factor, about: CGPoint(x: pivot.x - size.width * anchor.x, y: pivot.y - size.height * anchor.y))
    }
}

extension LoomCurve {
    package func bounded(_ longest: Double) -> LoomCurve { LoomCurve(kind: kind, duration: min(longest, duration), delay: min(longest, delay)) }
}

extension LoomRustReader {
    package static func observe(_ id: UInt64, _ command: [Value]) -> Self? { let b = LoomRustPacket(.list(command)).bytes; return try? Self(loom_page_observe(id, b, b.count).bytes()) }
    mutating func hostedMotion() -> LoomNativeMotion? {
        fields(LoomNativeMotion()) { motion, name, reader in
            switch name {
            case "enter": return reader.items({ LoomSlotTrack(&$0) }).map { motion.enter = $0 } != nil
            case "level": var level = 1.0; defer { motion.level = level }; return reader.number(&level)
            case "exit": motion.exit = (0..<2).compactMap { _ in reader.integer(8) }; return motion.exit?.count == 2
            case "growsFromPivot": motion.growsFromPivot = true; return reader.byte() == 2
            case "move": return reader.curve(&motion.move)
            case "glide": return reader.curve(&motion.plainGlide)
            default: return false
            }
        }
    }

    private mutating func curve(_ result: inout LoomCurve?) -> Bool {
        guard let curve = fields((timing: "", points: [Double](), duration: 0.0, delay: 0.0), { curve, name, reader in
            switch name {
            case "timing":
                curve.timing = reader.byte() == 5 ? reader.text() ?? "" : ""
                return !curve.timing.isEmpty
            case "points":
                curve.points = (reader.value()?.asList ?? []).compactMap(\.asDouble)
                return curve.points.count == 4
            case "duration": return reader.number(&curve.duration)
            case "delay": return reader.number(&curve.delay)
            default: return false
            }
        }) else { return false }
        let p = curve.points
        let kind: LoomCurve.Kind
        switch (curve.timing, p.count) {
        case ("spring", 4): kind = .spring(mass: p[0], stiffness: p[1], damping: p[2], springDuration: p[3])
        case ("bezier", 4): kind = .bezier(p[0], p[1], p[2], p[3])
        case (let name, 0) where LoomTiming.names.dropFirst().contains(name): kind = .timing(name)
        default: return false
        }
        result = LoomCurve(kind: kind, duration: curve.duration, delay: curve.delay)
        return true
    }

    private mutating func number(_ result: inout Double) -> Bool {
        guard byte() == 4, let number = double() else { return false }
        result = number
        return true
    }

    private mutating func fields<T>(_ start: T, _ read: (inout T, String, inout LoomRustReader) -> Bool) -> T? {
        guard byte() == 7, let count = count() else { return nil }
        var result = start
        for _ in 0 ..< count { guard let name = text(), read(&result, name, &self) else { return nil } }
        return result
    }
}

package struct LoomSlotTrack: Hashable {
    package let kind: UInt8, span: [Double], times: [Double], values: [[Double]]

    package init?(_ r: inout LoomRustReader, kind: UInt8? = nil) {
        func numbers(_ count: Int) -> [Double]? {
            let found = (0..<count).compactMap { _ in r.double() }
            return found.count == count ? found : nil
        }
        guard let kind = kind ?? r.byte(), let span = numbers(5), let count = r.count(), let width = r.count() else { return nil }
        let rows = (0..<count).compactMap { _ in numbers(width + 1) }
        guard rows.count == count else { return nil }
        (self.kind, self.span, times, values) = (kind, span, rows.map { $0[0] }, rows.map { Array($0.dropFirst()) })
    }
}

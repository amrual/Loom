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
        return reader.items(minimum: 49) { LoomSlotTrack(&$0) } ?? []
    }

    package func tracks(leaves: Bool = false, isEntering: Bool = false, size: CGSize, anchor: CGPoint, flipped: Bool, from model: LoomTransform3D, opacity: Double, springPivot: () -> CGPoint? = { nil }) -> [(key: String, track: LoomLayerTrack)] {
        let keys = leaves ? Self.exitKeys : Self.appearKeys, pivot = growsFromPivot && !leaves ? springPivot() : nil
        return (leaves ? asked(isEntering) : enter).map { track in
            if track.kind == 9 { return (keys[2], LoomLayerTrack(track, "opacity", stays: leaves) { .number($0[0] * opacity) }) }
            if track.kind == 6 { return (keys[0], LoomLayerTrack(track, "transform", stays: leaves) { .transform(model.concatenating(Self.scaledTransform($0[0], size: size, anchor: anchor, pivot: pivot))) }) }
            return (keys[track.kind == 10 ? 0 : 1], LoomLayerTrack(track, "position", isAdditive: true, stays: leaves) { .point(CGPoint(x: $0[0], y: flipped ? $0[1] : -$0[1])) })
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
        guard let flags = byte(), flags & 0xc0 == 0x80 else { return nil }
        var motion = LoomNativeMotion()
        if flags & 1 != 0 {
            guard let tracks = items(minimum: 49, { LoomSlotTrack(&$0) }) else { return nil }
            motion.enter = tracks
        }
        if flags & 2 != 0 {
            guard flags & 1 != 0, let level = double() else { return nil }
            motion.level = level
        }
        if flags & 4 != 0 {
            guard let page = integer(8), let key = integer(8) else { return nil }
            motion.exit = [page, key]
        }
        motion.growsFromPivot = flags & 8 != 0
        if flags & 16 != 0 {
            guard let curve = hostedCurve() else { return nil }
            motion.move = curve
        }
        if flags & 32 != 0 {
            guard let curve = hostedCurve() else { return nil }
            motion.plainGlide = curve
        }
        return motion
    }

    private mutating func hostedCurve() -> LoomCurve? {
        guard let kind = byte(), let duration = double(), let delay = double() else { return nil }
        var parsed = LoomParsedCurve()
        parsed.kind = UInt32(kind)
        parsed.duration = duration
        parsed.delay = delay
        if kind >= 6 {
            guard let a = double(), let b = double(), let c = double(), let d = double() else { return nil }
            (parsed.a, parsed.b, parsed.c, parsed.d) = (a, b, c, d)
        }
        return parsed.curve
    }
}

package struct LoomSlotTrack: Hashable {
    package let kind: UInt8, span: [Double], times: [Double], values: [[Double]]

    package init?(_ r: inout LoomRustReader, kind: UInt8? = nil) {
        func numbers(_ count: Int) -> [Double]? {
            var result: [Double] = []
            result.reserveCapacity(min(count, 16))
            for _ in 0..<count {
                guard let value = r.double() else { return nil }
                result.append(value)
            }
            return result
        }
        guard let tag = kind ?? r.byte(), let span = numbers(5), let count = r.count(), let width = r.count() else { return nil }
        guard kind != nil || (tag == 6 || tag == 9 ? width == 1 : (tag == 10 || tag == 11) && width == 2) else { return nil }
        var times: [Double] = [], values: [[Double]] = []
        for _ in 0..<count {
            guard let time = r.double(), let row = numbers(width) else { return nil }
            times.append(time)
            values.append(row)
        }
        (self.kind, self.span, self.times, self.values) = (tag, span, times, values)
    }
}

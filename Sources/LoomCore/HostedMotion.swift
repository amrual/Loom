import Foundation
import CLoomBridge
import LoomBridge
import LoomGeometry

package struct LoomNativeMotion: StylePart {
    static let defaults = LoomNativeMotion()
    package static let appearKeys = ["loom.appear", "loom.appearSlide", "loom.appearOpacity"]
    package static let exitKeys = ["loom.retireScale", "loom.retireSlide", "loom.retire"]
    static let property = UInt64(0x3fff)

    package fileprivate(set) var enter: [UInt8] = [], move: LoomCurve?, level: Double?, exit: [UInt64]?
    fileprivate var plainGlide: LoomCurve?, growsFromPivot = false
    package var glide: LoomCurve? { plainGlide ?? move }

    package func tracks(leaves: Bool = false, isEntering: Bool = false, size: CGSize, anchor: CGPoint, flipped: Bool, from model: LoomTransform3D, opacity: Double, springPivot: () -> CGPoint? = { nil }) -> [LoomLayerTrack] {
        var input = enter
        if leaves {
            guard let exit, var reply = LoomRustReader.observe(exit[0], [.string("hostedExit"), .int(Int(truncatingIfNeeded: exit[1])), .bool(isEntering)]),
                  let tracks = reply.hostedTracks() else { return [] }
            input = tracks
        }
        guard !input.isEmpty else { return [] }
        let pivot = growsFromPivot && !leaves ? springPivot() : nil
        var pose = LoomLayerPose(model: (model.m11, model.m12, model.m13, model.m14, model.m21, model.m22, model.m23, model.m24,
                                         model.m31, model.m32, model.m33, model.m34, model.m41, model.m42, model.m43, model.m44),
                                 width: size.width, height: size.height, anchorX: anchor.x, anchorY: anchor.y, pivotX: Double(pivot?.x ?? 0),
                                 pivotY: Double(pivot?.y ?? 0), opacity: opacity, flipped: flipped, pivot: pivot != nil, leaves: leaves)
        var buffer = [UInt8](repeating: 0, count: 4096)
        let answer = loom_layer_tracks(input, input.count, LoomLayerSurface(), &buffer, buffer.count, nil, nil, nil, nil, 0, nil, LoomRowEvent(), nil, nil, nil, &pose, nil, nil, 0)
        guard answer.state == LOOM_BRIDGE_DONE, let bytes = answer.id == 0 ? buffer : try? answer.bytes() else { return [] }
        var reader = LoomRustReader(bytes, count: answer.length)
        return reader.items { LoomLayerTrack(&$0, color: nil) } ?? []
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
            guard let tracks = hostedTracks() else { return nil }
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
            guard let curve = frameCurve(timed: true)?.curve else { return nil }
            motion.move = curve
        }
        if flags & 32 != 0 {
            guard let curve = frameCurve(timed: true)?.curve else { return nil }
            motion.plainGlide = curve
        }
        return motion
    }
}

package struct LoomSlotTrack: Hashable {
    package let kind: UInt8, span: [Double], rows: [UInt8], width: Int, count: Int

    package init?(_ r: inout LoomRustReader, kind: UInt8) {
        let span = (0..<5).compactMap { _ in r.double() }
        guard span.count == 5, let count = r.count(), let width = r.count(), width > 0 else { return nil }
        let length = (count * 8).multipliedReportingOverflow(by: width + 1)
        guard !length.overflow, let rows = r.take(length.partialValue) else { return nil }
        (self.kind, self.span, self.rows, self.width, self.count) = (kind, span, rows, width, count)
    }
}

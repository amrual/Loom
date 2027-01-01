import Foundation
import LoomCore

enum LoomHostedGlassPoolPolicy {
    static func poolKey(appearance: String?, forceBlur: Bool) -> String {
        (appearance ?? "") + (forceBlur ? "#blur" : "")
    }

    static func allowsReuse(_ reuse: Value?) -> Bool {
        reuse != .bool(false)
    }

    static func canRecycle(reuse: Value?, count: Int) -> Bool {
        allowsReuse(reuse) && count < 8
    }

    static func reuseIndex<Slot>(in pool: [Slot], matchesSpec: (Slot) -> Bool, matchesTint: (Slot) -> Bool) -> Int? {
        pool.lastIndex(where: matchesSpec) ?? pool.lastIndex(where: matchesTint) ?? pool.indices.last
    }

    static func canSkip(blends: Bool, sameGeneration: Bool, sameRadius: Bool, sameBackdrop: @autoclosure () -> Bool) -> Bool {
        blends && sameGeneration && sameRadius && sameBackdrop()
    }

    static func needsUpdate(blends: Bool, resized: Bool, specChanged: @autoclosure () -> Bool, generationChanged: Bool) -> Bool {
        (!blends && resized) || specChanged() || generationChanged
    }

    static func clipRadius(_ radius: CGFloat, size: CGSize, clip: Bool) -> CGFloat {
        clip ? min(radius, min(size.width, size.height) / 2) : 0
    }

    enum Mask<Image> {
        case image(Image)
        case outline
        case none
    }

    static func mask<Image>(_ value: Value, images: ((String) -> Image?)?, hasPath: Bool) -> Mask<Image> {
        if case let .record(r) = value, let name = r["image"]?.text, let image = images?(name) {
            return .image(image)
        }
        return hasPath ? .outline : .none
    }

    static func shift(offset: CGFloat, flipped: Bool, height: CGFloat) -> (scaleY: CGFloat, x: CGFloat, y: CGFloat) {
        (flipped ? -1 : 1, offset, flipped ? height - offset : offset)
    }
}

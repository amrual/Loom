import Foundation
import LoomCore

enum LoomHostedGlassPoolPolicy {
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

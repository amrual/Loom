import Foundation
import LoomCore

enum LoomHostedGlassPoolPolicy {
    enum Mask<Image> {
        case image(Image)
        case outline
        case none
    }

    static func mask<Image>(_ name: String?, images: ((String) -> Image?)?, hasPath: Bool) -> Mask<Image> {
        if let name, let image = images?(name) {
            return .image(image)
        }
        return hasPath ? .outline : .none
    }

    static func shift(offset: CGFloat, flipped: Bool, height: CGFloat) -> (scaleY: CGFloat, x: CGFloat, y: CGFloat) {
        (flipped ? -1 : 1, offset, flipped ? height - offset : offset)
    }
}

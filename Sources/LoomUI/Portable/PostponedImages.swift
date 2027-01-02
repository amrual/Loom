import Foundation
import LoomCore

enum LoomImageVisibility {
    static func isVisible(_ frame: CGRect, of image: Element, in bounds: CGRect, clip: (Element) -> CGRect?) -> Bool {
        var viewport = bounds
        var parent = image.layoutParent
        while frame.intersects(viewport) {
            guard let ancestor = parent else { return true }
            if ancestor.kind.isScroll, let clip = clip(ancestor) { viewport = viewport.intersection(clip) }
            parent = ancestor.layoutParent
        }
        return false
    }
}

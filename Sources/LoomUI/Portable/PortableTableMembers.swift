#if LOOM_PORTABLE
import Foundation
import LoomCore

public extension LoomView {
    func isAccessibilityElement() -> Bool { hostAccessibilityIsElement?() ?? !isAccessibilityHidden }

    var pointerCursor: ((CGPoint) -> String?)? {
        get { surface.pointerCursor }
        set { surface.pointerCursor = newValue }
    }
    func isLifted(_ element: Element) -> Bool { surface.isLifted(element) || unprojectedFrame(of: element) != nil }

    func textAction(at point: CGPoint) -> (id: String, payload: Value, frame: CGRect, cursor: String)? {
        surface.textAction(at: point).map { hit in (hit.id, hit.payload, hit.frame, hit.cursor) }
    }
}

public extension LoomPageView { func setPointerCursor(_ name: ((CGPoint) -> String?)?) { pointerCursor = name } }

extension LoomView {
    func prepareRenderedImage() { updateIfPending() }
    func didAutoscroll(_ element: Element) {}
}
#endif

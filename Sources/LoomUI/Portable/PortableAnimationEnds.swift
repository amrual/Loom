#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

private extension SimpleLayer {
    var transitionEnd: Double? { [runs?.transitionEnd, keyframes?.transitionEnd, (self as? LoomViewLayer)?.press?.transitionEnd].compactMap { $0 }.max() }

    func dropUnattendedMotion() {
        runs?.removeUnattended()
        if keyframes?.isUnattended == true { removeKeyframes() }
        for layer in sublayers ?? [] { layer.dropUnattendedMotion() }
    }
}

public extension LoomHostView {
    func transitionEnd(from now: TimeInterval) -> TimeInterval {
        sequence(first: self, next: \.superview).reduce(now) { max($0, $1.transitionEnd ?? now, $1.madeLayer?.transitionEnd ?? now) }
    }

    func dropAppearAnimations() {
        dropUnattendedMotion()
        madeLayer?.dropUnattendedMotion()
        for view in subviews { view.dropAppearAnimations() }
    }
}

public extension LoomView {
    func protectFromCapture(element id: String, _ isProtected: Bool) {
        if let element = element(id: id) { runtime.protectFromCapture(element, isProtected) }
    }
}
#endif

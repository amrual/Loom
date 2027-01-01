import Foundation
import LoomCore
import LoomGeometry

extension LoomView {
    func scrollAxis(_ scroll: Element, to offset: CGFloat, animated: Bool) {
        if scroll.kind == .hscroll {
            let current = scroll.scrollPosition, target = scroll.clampedScrollOffset(offset)
            if !rustScrollSurface, !scroll.isPager, animated, target != current { scroll.revealAnimationFrom = visualScrollOffset(of: scroll).x }
            self.scroll(scroll, byX: target - current)
        } else { self.scroll(scroll, toOffset: offset, animated: animated) }
    }
}

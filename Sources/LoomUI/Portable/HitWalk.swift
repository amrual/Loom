import Foundation
import LoomCore

protocol LoomHitWalkHost: LoomHitPoseHost {
    func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)?
}

extension LoomRustSession {
    /// The topmost element under the point that `match` takes, as the page answers it.
    func pageHit(_ point: CGPoint, _ match: (Element) -> Bool) -> (element: Element, local: CGPoint)? {
        guard var hits = request([.string("hitTargets"), .double(Double(point.x)), .double(Double(point.y))], observing: true) else { return nil }
        while let id = hits.integer(8), let node = hits.count(), let x = hits.double(), let y = hits.double() {
            guard let element = projectedElement(instance: id), element.node == Int32(truncatingIfNeeded: node),
                  !sequence(first: element, next: \.parent).contains(where: \.style.hidden), match(element) else { continue }
            return (element, CGPoint(x: x, y: y))
        }
        return nil
    }
}

#if LOOM_PORTABLE
public extension LoomView {
    func deepestElement(at point: CGPoint, where match: (Element) -> Bool) -> Element? {
        return hit(runtime.root, point, match)?.0
    }
    func interactiveElement(at point: CGPoint) -> Element? { deepestElement(at: point, where: isInteractive) }
    func takesClick(at point: CGPoint) -> Bool { paintsBackground || pageTakesClick(at: point) }
}
#endif

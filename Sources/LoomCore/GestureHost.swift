import Foundation

public struct LoomGestureTarget {
    public weak var element: Element?
    private let anchor: LoomLazyAnchor?

    public init(_ element: Element, in runtime: LoomRustSession) {
        self.element = element
        anchor = LoomLazyAnchor.capture(for: element, in: runtime)
    }

    @discardableResult
    public mutating func follow(in runtime: LoomRustSession) -> Element? {
        if let anchor { element = anchor.resolve(current: element, in: runtime); return element }
        return element.flatMap { LoomLazyAnchor.isAttached($0, in: runtime) ? $0 : nil }
    }
}

package struct LoomGestureState {
    package var drag: LoomDragGesture?
    package var press: LoomGestureTarget?
    package var pressedPoint: CGPoint = .zero
    package weak var magnifyTarget: Element?, rotateTarget: Element?
    package var magnifyResolved = false, rotateResolved = false

    package init() {}

    package func pinchTarget(for kind: LoomEventKind) -> Element? { kind == .rotate ? rotateTarget : magnifyTarget }

    func isPinchResolved(for kind: LoomEventKind) -> Bool { kind == .rotate ? rotateResolved : magnifyResolved }

    mutating func setPinch(_ kind: LoomEventKind, target: Element?, resolved: Bool) {
        if kind == .rotate { (rotateTarget, rotateResolved) = (target, resolved) }
        else { (magnifyTarget, magnifyResolved) = (target, resolved) }
    }
}

package protocol LoomGestureHost: AnyObject {
    var runtime: LoomRustSession { get }
    var gestures: LoomGestureState { get set }
    var dragThreshold: CGFloat { get }
    var tracksPointer: Bool { get set }
    var heldElement: Element? { get }

    func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)?
    func isInteractive(_ e: Element) -> Bool
    func isBusy(_ e: Element) -> Bool
    func isMirrored(_ e: Element) -> Bool
    func pointInElement(_ p: CGPoint, of e: Element) -> CGPoint?
    func updateNow()
}

package extension LoomGestureHost {
    func isBusy(_ e: Element) -> Bool { runtime.hasBusy && e.isInBusySubtree }
}

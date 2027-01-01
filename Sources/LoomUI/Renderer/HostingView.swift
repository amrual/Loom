import Foundation
import LoomCore
@_spi(LoomDesktop) import LoomUI

extension Screen: LoomScrollSurface {
    package func advanceScroll(at time: Double) -> Bool { hostedPage?.advanceSlots(at: time) == true }
    func missedLayers(_ p: CGPoint) -> [Value] { hostingView?.missedLayers(at: p) ?? [] }
    func hostInHitShape(_ e: Element, _ p: CGPoint) -> Bool { hostingView?.inHitShape(e, p) ?? e.inHitShape(p) }
    var allowsPressScaling: Bool { LoomView.allowsPressScaling }
    var ignoresPointer: Bool { hostingView.map { $0.window == nil || sequence(first: $0 as LoomHostView, next: \.superview).contains { !$0.userInteractionEnabled } } == true }
    func beforePress(_ p: CGPoint) -> CGPoint { hostingView?.placeBeforePress(p) ?? p }
    var hostBounces: Bool { hostingView?.scrollElasticity != LoomScrollElasticity.none }
    var hostRow: Element? { hostingView?.accessibilityRow }
    func hostRaises(_ e: Element) -> Bool { hostingView?.raises(e) != false }
    var hostRaiseFlags: Value { hostingView.map { .int($0.raiseHost) } ?? .null }
    func hostTakesRaised(_ p: CGPoint, over scroll: ObjectIdentifier) -> Bool { hostingView?.takesRaisedPress(at: p, over: scroll) == true }
    var hostLeavesOut: (Element) -> Bool { hostingView?.leavesOutAccessibilityRow() ?? { _ in false } }
    func hostFocuses(_ e: Element) { hostingView?.focusHostedControl(e) }
    func hostShows(_ e: Element) -> Bool { hostingView?.prepareAccessibilityRowAction(e) != false }
    func hostKeepsFocus(at p: CGPoint) -> Bool { hostingView?.preservesPointerFocus?(p) == true }
    var hostTakesFocus: Bool { hostingView?.acceptsFocus != false }
    var hearsPointer: Bool { hostingView?.hearsPointer != false }
    var allowsKeys: Bool { hostingView?.allowsKeys ?? true }
    var hostHasFocus: Bool {
        guard let view = hostingView, let window = view.window else { return true }
        return window.focusTarget === view && view.isReachable && allowsKeys
    }
    func checksWindowPointer(_ e: Element) -> Bool { hostingView?.checksWindowPointer(e) == true }
    func pressedHit(_ e: Element, at p: CGPoint) -> CGPoint? { hostingView.map { $0.pressedHit(e, at: p) } ?? hit(p, { $0 === e })?.local }
    func passSecondary() { LoomPortableInput.shared.currentEvent.map { hostingView?.nextResponder?.rightMouseDown(with: $0) } }
    func windowPointerHit(_ e: Element, at p: CGPoint) -> CGPoint? {
        hostingView.flatMap { $0.windowPointerHit(e, in: $0.window, at: $0.convert(p, to: nil))?.local }
    }
    func pressOutsideGlass(_ e: Element, at p: CGPoint) { hostingView?.pressOutsideGlass(e, at: p) }
    func dragOutsideGlass(to p: CGPoint) { hostingView?.dragOutsideGlass(to: p) }
    func releaseOutsideGlass() { hostingView?.releaseOutsideGlass() }
    var hostLoopPause: Value { hostingView.map { view in view.pausedLoops().map { $0(runtime.root) ? .bool(true) : view.inactivePauseRootId.map(Value.string) ?? .bool(false) } ?? .bool(false) } ?? .null }
    func cancelHostedRowEntrance(of element: Element) { hostingView.map { LoomRowMotion.cancelEntrance(of: element, in: $0) } }
}

extension LoomHostView {
    static func reachableRoots(in root: LoomHostView) -> [LoomHostView]? { LoomMenuWindow.accessibilityChildren(of: root) ?? LoomDocumentModal.accessibilityChildren(of: root) }
    var coversPanes: Bool {
        self is LoomMenuPanel || self === (superview?.superview as? LoomDocumentModalView)?.containerHost
    }

    var isReachable: Bool { window.map { $0.system?.hasSheetOrMenu($0) != true && Self.reachableRoots(in: $0.root)?.contains { isDescendant(of: $0) } != false } ?? true }
}

import Foundation
import LoomCore

final class LoomChildDocumentControl: LoomHostProvider {
    let child: any LoomPageView
    let nativeHost: LoomHost
    let followsAncestorOpacity: Bool
    let followsAncestorMotion: Bool
    let followsAncestorTransforms: Bool
    let drawsOutsideFrame: Bool
    let hitPolicy: LoomNativeHitPolicy
    private var state: Value
    private var themeIdentity: Int?

    init(child: any LoomPageView, state: Value, spec: LoomChildDocument) {
        self.child = child
        self.state = state
        followsAncestorOpacity = spec.followsAncestorOpacity
        followsAncestorMotion = spec.followsAncestorMotion
        followsAncestorTransforms = spec.followsAncestorTransforms
        drawsOutsideFrame = spec.drawsOutsideFrame
        hitPolicy = spec.hitPolicy
        nativeHost = child.embeddedInHost(drawsOutsideFrame: spec.drawsOutsideFrame)
    }

    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {
        if LoomChildDocumentPolicy.shouldApplyTheme(previous: themeIdentity, next: theme.identity) { child.replaceTheme(theme) }
        themeIdentity = theme.identity
        write(element.embedState)
    }

    func write(_ next: Value) {
        guard next != state else { return }
        let previous = state
        state = next
        let changed = LoomChildDocumentPolicy.writeChanges(from: previous, to: next) { name, value in
            child.runtime.set(name, value)
        }
        if changed { child.updateNow() }
    }

    func overflowingHit(at point: CGPoint, from outer: LoomPlatformView?) -> LoomPlatformView? {
        guard drawsOutsideFrame, hitPolicy != .none, let host = child.superview, !child.isHiddenOrHasHiddenAncestor else { return nil }
        let inHost = host.convert(point, from: outer)
        guard !child.frame.contains(inHost) else { return nil }
        let local = child.convert(inHost, from: host)
        for sub in child.subviews.reversed() where !sub.isHidden {
            if let hit = sub.hitTest(local) { return hit }
        }
        return hitPolicy == .view && child.hitsControl(at: local) ? child : nil
    }
}

protocol LoomChildHost: AnyObject {
    var childDocuments: [String: LoomChildDocument] { get }
    var pendingChildViews: LoomPendingChildren<LoomChildDocumentControl> { get set }
    var trust: LoomTrust { get }
    var theme: LoomTheme { get }
    func childDocumentControl(of element: Element) -> LoomChildDocumentControl?
}

#if LOOM_PORTABLE
extension LoomView: LoomChildHost {
    public func childView(id: String) -> (any LoomPageView)? {
        let matches = childSlots.filter { $0.style.id == id }
        return matches.count == 1 ? childDocumentControl(of: matches[0])?.child : nil
    }
}
#endif

extension LoomChildHost {
    func makeChildDocumentControl(_ slot: LoomMediaSlot) -> LoomChildDocumentControl? {
        guard let spec = childDocuments[slot.image] else { return nil }
        let state = slot.embedState
        guard let view = spec.makeView(parentTrust: trust, theme: theme, state: state) else { return nil }
        return LoomChildDocumentControl(child: view, state: state, spec: spec)
    }

    func measureChildDocument(_ slot: LoomMediaSlot, maxWidth: CGFloat, id: UInt64?, owner: Element?) -> CGSize? {
        guard childDocuments[slot.image] != nil else { return nil }
        let target = owner?.style.image == slot.image ? owner : nil
        let existing = target.flatMap { childDocumentControl(of: $0) ?? pendingChildViews.control(for: $0) }
        if pendingChildViews.measuredLastPass {
            pendingChildViews.measured.removeAll(keepingCapacity: true)
            pendingChildViews.measuredLastPass = false
        }
        let measured = id.flatMap { pendingChildViews.measured[$0] }
        let pending = measured?.image == slot.image ? measured?.control : nil
        guard let control = existing ?? pending ?? makeChildDocumentControl(slot) else { return nil }
        if let id, existing == nil && pending == nil { pendingChildViews.measured[id] = (slot.image, control) }
        else if id == nil, let target, existing == nil { pendingChildViews.hold(control, for: target) }
        control.write(slot.embedState)
        return control.child.measurePage(in: CGSize(width: LoomChildDocumentPolicy.measurementWidth(maxWidth), height: .infinity))
    }
}

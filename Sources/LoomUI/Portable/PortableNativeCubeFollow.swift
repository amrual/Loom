#if LOOM_PORTABLE
import Foundation
import CLoomBridge
import LoomBridge
import LoomCore
import LoomGeometry
import LoomNavigation

extension LoomView {
    struct CubeFollower {
        weak var element: Element?
        weak var view: LoomHostView?
        let hidden: Bool, opacity: CGFloat, transform: LoomTransform
        let token = NSObject()
    }

    private func restoreCube(_ former: CubeFollower) {
        guard let view = former.view, let layer = view.madeLayer else { return }
        let owner = slots?.element(of: view), registry = slots, page = presentedPage
        func current() -> Bool { registry === slots && page === presentedPage && owner === slots?.element(of: view) && owner.flatMap { cubeFollowers[ObjectIdentifier($0)]?.view } !== view }
        guard current() else { return }
        resetOpacity(of: view, restoringAlpha: false)
        layer.followsProjectedSlot = false
        layer.setAffineTransform(former.transform)
        guard current() else { return }
        view.alphaValue = former.opacity
        if current() { view.isHidden = former.hidden }
    }

    // Clear former owners before applying new ones: a control can be passed
    // to another slot during mounting.
    func retireCubeFollows() {
        for (id, follower) in cubeFollowers {
            guard cubeFollowers[id]?.token === follower.token else { continue }
            if let e = follower.element, let view = follower.view,
               pageSlots.mount(of: e)?.cubePresentation != nil, slots?.host(of: e)?.hostView === view, view.superview === self { continue }
            cubeFollowers[id] = nil
            let registry = slots, page = presentedPage, owner = follower.view.flatMap { slots?.element(of: $0) }
            restoreCube(follower)
            if let view = follower.view, let owner, registry === slots, page === presentedPage, owner === slots?.element(of: view),
               pageSlots.mount(of: owner)?.cubePresentation == nil, slots?.control(of: owner)?.followsAncestorOpacity == true { view.alphaValue = 1 }
        }
    }

    func followCube(_ slot: LoomPageSlots.Mount, view: LoomHostView, control: LoomNativeControl) -> Bool {
        guard let face = slot.cubePresentation, view.superview === self else { return false }
        let id = ObjectIdentifier(slot.element), page = presentedPage, registry = slots
        guard let layer = view.layer, page === presentedPage, registry === slots, slots?.host(of: slot.element)?.hostView === view else { return true }
        let binding = cubeFollowers[id] ?? CubeFollower(element: slot.element, view: view, hidden: view.isHidden, opacity: view.alphaValue, transform: layer.affineTransform)
        cubeFollowers[id] = binding
        func current() -> Bool { cubeFollowers[id]?.token === binding.token && page === presentedPage && registry === slots && slots?.host(of: slot.element)?.hostView === view && view.superview === self }
        let flat = face.pose.flattened(around: face.reference)
        let anchor = view.convert(CGPoint(x: view.bounds.minX + view.bounds.width * layer.anchorPoint.x,
                                          y: view.bounds.minY + view.bounds.height * layer.anchorPoint.y), to: self)
        layer.followsProjectedSlot = true
        let local = LoomTransform(a: flat.a, b: flat.b, c: flat.c, d: flat.d,
            tx: flat.a * anchor.x + flat.c * anchor.y + flat.tx - anchor.x,
            ty: flat.b * anchor.x + flat.d * anchor.y + flat.ty - anchor.y)
        let atRest = abs(local.a - 1) < 1e-9 && abs(local.b) < 1e-9 && abs(local.c) < 1e-9 && abs(local.d - 1) < 1e-9
            && abs(local.tx) < 1e-9 && abs(local.ty) < 1e-9
        layer.setAffineTransform(atRest ? .identity : local)
        guard current() else { return true }
        let ancestor = control.followsAncestorOpacity ? slot.opacity : slot.pathOpacity ?? 1
        let alpha = face.visible ? CGFloat(min(1, max(0, face.alpha * ancestor))) : 0
        if view.alphaValue != alpha { view.alphaValue = alpha }
        if current() { view.isHidden = binding.hidden || !face.visible }
        return true
    }

    func endCubeFollow(for element: Element) {
        if let former = cubeFollowers.removeValue(forKey: ObjectIdentifier(element)) { restoreCube(former) }
        if cubeFollowers.isEmpty { endCubeFrames() }
    }

    func endCubeFollows() {
        let former = cubeFollowers
        cubeFollowers.removeAll()
        endCubeFrames()
        former.values.forEach(restoreCube)
    }

    private func endCubeFrames() { cubeFrames?.stop(); cubeFrames = nil }

    // The full desktop already advances its Rust page. The bare portable host
    // only needs frame sampling while the page reports a moving cube face.
    func followCubeFrames(_ page: LoomBridgeObject) {
        guard page === presentedPage else { return }
        let moving = surface is LoomPlainSurface && cubeFollowers.values.contains {
            $0.element.flatMap { pageSlots.mount(of: $0)?.cubePresentation?.moving } == true
        }
        guard moving else { endCubeFrames(); return }
        if cubeFrames?.page == page.id { return }
        endCubeFrames()
        let id = page.id
        cubeFrames = (id, loomFrames(maxFps: 60) { [weak self, weak page] _ in
            guard let self, self.cubeFrames?.page == id else { return }
            let time = self.runtime.pageTime
            guard let page, page === self.presentedPage, time.isFinite else { self.endCubeFrames(); return }
            let packet = Array("LPI0".utf8) + (0..<8).map { UInt8(truncatingIfNeeded: time.bitPattern >> (8 * $0)) }
            guard page.use({ loom_page_advance($0, packet, packet.count) }).state == LOOM_BRIDGE_DONE else { self.endCubeFrames(); return }
            self.mountMedia(collecting: true)
        })
    }
}
#endif

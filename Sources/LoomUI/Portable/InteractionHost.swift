import Foundation
import LoomApp; import LoomCore

protocol LoomInteractionProxy: AnyObject {
    var isHeld: Bool { get }
    var capturesSnapshot: Bool { get set }
    func place(_ frame: CGRect, cornerRadius: CGFloat)
    func detach()
}

protocol LoomInteractionHost: AnyObject {
    associatedtype Proxy: LoomInteractionProxy

    var interactionRoot: Element { get }
    var interactionBounds: CGRect { get }
    var interactionScale: CGFloat { get }
    var interactionProxies: [String: Proxy] { get set }
    var interactionHidden: Set<String> { get set }

    func interactionElement(_ id: String) -> Element?
    func interactionFrame(_ element: Element) -> CGRect
    func interactionRadius(_ element: Element) -> CGFloat
    func makeInteractionProxy(_ id: String) -> Proxy
    func attachInteractionProxy(_ proxy: Proxy)
    func concealElement(_ hidden: Bool, id: String)
    func interactionPicture(of element: Element) -> LoomInteractionPicture<LoomPixelImage>
    func drawnPicture(of element: Element, on canvas: LoomInteractionCanvas) -> LoomPixelImage?
    func interactionDidChange()
}

extension LoomInteractionHost {
    func interactionProxy(id: String, capturesSnapshot: Bool) -> Proxy? {
        guard let element = interactionElement(id) else {
            dropInteractionProxy(id: id)
            return nil
        }
        let frame = interactionFrame(element)
        guard LoomInteractionRules.hasProxy(frame, in: interactionBounds) else {
            dropInteractionProxy(id: id)
            return nil
        }
        let proxy: Proxy
        if let current = interactionProxies[id] {
            proxy = current
        } else {
            pruneDetachedInteractionProxies()
            proxy = makeInteractionProxy(id)
            interactionProxies[id] = proxy
        }
        proxy.capturesSnapshot = capturesSnapshot
        proxy.place(frame, cornerRadius: LoomInteractionRules.cornerRadius(element.style, layer: interactionRadius(element), size: frame.size))
        attachInteractionProxy(proxy)
        return proxy
    }

    func dropInteractionProxy(id: String) {
        guard let proxy = interactionProxies[id], LoomInteractionRules.canDrop(isHeld: proxy.isHeld, isHidden: interactionHidden.contains(id)) else { return }
        forgetInteractionProxy(proxy, id: id)
    }

    func pruneDetachedInteractionProxies() {
        guard !interactionProxies.isEmpty else { return }
        let live = LoomInteractionRules.liveIDs(under: interactionRoot, among: Set(interactionProxies.keys))
        for id in Array(interactionProxies.keys) where !live.contains(id) { dropInteractionProxy(id: id) }
    }

    func releaseInteraction(id: String) {
        holdInteraction(false, id: id)
        if let proxy = interactionProxies[id] { forgetInteractionProxy(proxy, id: id) }
    }

    func holdInteraction(_ held: Bool, id: String) {
        interactionDidChange()
        LoomInteractionRules.conceal(id, held, in: &interactionHidden)
        concealElement(held, id: id)
    }

    func interactionSnapshot(id: String, scale: CGFloat? = nil) -> LoomPixelImage? {
        guard let element = interactionElement(id), !sequence(first: element, next: \.parent).contains(where: { $0.style.preventsCapture }) else { return nil }
        var picture = interactionPicture(of: element)
        if scale != nil, case .contents = picture { picture = .drawn }
        return picture.image { LoomInteractionCanvas(interactionFrame(element), scale: scale ?? interactionScale).flatMap { drawnPicture(of: element, on: $0) } }
    }

    func applyInteractionHidden() { for id in interactionHidden { concealElement(true, id: id) } }

    private func forgetInteractionProxy(_ proxy: Proxy, id: String) {
        proxy.detach()
        interactionProxies[id] = nil
    }
}

#if LOOM_PORTABLE
public extension LoomView {
    func snapshot(id: String, scale: CGFloat? = nil) -> LoomPixelImage? {
        #if os(macOS) && !LOOM_PORTABLE
        if showsRustRows {
            let scale = scale ?? max(1, window?.backingScaleFactor ?? themeScale)
            guard let frame = displayedPart(id: id)?.frame, let root = layer, LoomElementPicturePlan.fits(frame.size, scale: scale) else { return nil }
            let layers = attachmentLayers(id: id), held = interactionHidden.contains(id) ? layers.filter(\.isHidden) : []
            return LoomInteractionRules.whileShown(!held.isEmpty, { hidden in LoomLayerTransaction.still { held.forEach { $0.isHidden = hidden } } }) {
                LoomLayerSnapshot.image(of: layers, in: frame, relativeTo: root, scale: scale)
            }
        }
        #endif
        prepareRenderedImage()
        return interactionSnapshot(id: id, scale: scale)
    }
}
#endif

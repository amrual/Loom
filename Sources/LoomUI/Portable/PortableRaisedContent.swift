#if LOOM_PORTABLE
import Foundation
import LoomCore

@_spi(LoomDesktop) public struct LoomScrollRaise {
    public let scroll: Int
    public internal(set) var views: Set<ObjectIdentifier>
}

extension LoomView {
    private var liftsOverMedia: Bool { liftsContentOverMedia && mediaFollowsScroll && LoomOverMediaOrder.enabled }

    private var raisesInScrolls: Bool {
        aboveNativesInScrolls && LoomMediaScrollContainerPolicy.allowsRaisedHost(
            isVerticalScroll: true, attached: true, mediaFollowsScroll: mediaFollowsScroll, hostedViewsFollowScroll: hostedViewsFollowScroll
        )
    }

    @_spi(LoomDesktop) public var raiseFlags: Int {
        (raisesInScrolls ? 1 : 0) | (liftsOverMedia ? 2 : 0) | (mediaFollowsScroll ? 4 : 0) | (hostedViewsFollowScroll ? 8 : 0)
    }

    @_spi(LoomDesktop) public var raisesInForeground: Bool { (documentLayer as? LoomLayerHostRootLayer)?.host?.foreground.superlayer != nil }

    @_spi(LoomDesktop) public func takesRaisedPress(at p: CGPoint, over scroll: Int) -> Bool {
        scrollRaises.contains { $0.scroll == scroll } && raisedContentHit(at: p, over: scroll)
    }

    /// Whether a press at the point is one of the page's views over the host's natives: of the plane of
    /// `scroll`, or of the root, and only of what is drawn above `part`. The page decides; a hosted layer
    /// with a shape of its own is asked when the page names its slot, at most once for a press.
    func raisedContentHit(at p: CGPoint, over scroll: Int? = nil, above part: Int? = nil) -> Bool {
        guard runtime.document.uses(.aboveNatives) || liftsOverMedia, let page = presentedPage else { return false }
        var shaped: [Int: (layer: LoomMountedLayer, shape: LoomHostedHitShape)] = [:], missed: [Value] = []
        for (id, slot) in pageSlots.mounts {
            guard let layer = mountedLayer(slot.element), layer.isCurrent, let shape = layer.hosted as? LoomHostedHitShape else { continue }
            shaped[Int(truncatingIfNeeded: id)] = (layer, shape)
        }
        while var reply = page.observe([.string("foreground"), .double(p.x), .double(p.y), scroll.map(Value.int) ?? .null, part.map(Value.int) ?? .null,
                                        .list(shaped.keys.sorted().map(Value.int)), .list(missed)]), let answer = reply.byte() {
            guard answer == 2, let id = reply.integer(8), let asked = shaped.removeValue(forKey: Int(truncatingIfNeeded: id)) else { return answer == 1 }
            if !asked.shape.takesPointer(at: asked.layer.view.convert(p, from: self)) { missed.append(.int(Int(truncatingIfNeeded: id))) }
        }
        return false
    }

    func liesUnderRaisedContent(_ view: LoomHostView, at p: CGPoint) -> Bool {
        guard !scrollRaises.isEmpty else { return false }
        let views = paintedSubviews
        guard let index = views.firstIndex(where: view.isDescendant) else { return false }
        return scrollRaises.contains { raise in
            views[index...].contains { raise.views.contains(ObjectIdentifier($0)) } && raisedContentHit(at: p, over: raise.scroll)
        }
    }

    func syncRaisedContent(media: some Sequence<Element>, hosted views: @autoclosure () -> [(element: Element, view: LoomHostView)]) {
        (scrollRaises, viewsInRaisedParts) = ([], [])
        guard runtime.document.uses(.aboveNatives) || liftsOverMedia || asksRaised, let page = presentedPage else { return }
        asksRaised = liftsOverMedia
        let slots = Dictionary(pageSlots.mounts.map { (ObjectIdentifier($0.value.element), Int(truncatingIfNeeded: $0.key)) }, uniquingKeysWith: { $1 })
        var hosted: [Int: LoomHostView] = [:]
        for (element, view) in views() { if let id = slots[ObjectIdentifier(element)] { hosted[id] = view } }
        let shownMedia = media.compactMap { slots[ObjectIdentifier($0)] }
        guard var reply = page.observe([.string("hostedPlanes"), .int(raiseFlags), .list(shownMedia.map(Value.int)), .list(hosted.keys.sorted().map(Value.int))]),
              let scrolls = reply.count() else { return }
        for _ in 0 ..< scrolls {
            guard let scroll = reply.integer(8), let count = reply.count() else { return }
            let inside = (0 ..< count).compactMap { _ in reply.integer(8).flatMap { hosted[Int(truncatingIfNeeded: $0)] } }
            scrollRaises.append(LoomScrollRaise(scroll: Int(truncatingIfNeeded: scroll), views: Set(inside.map(ObjectIdentifier.init))))
        }
        for _ in 0 ..< (reply.count() ?? 0) {
            guard let id = reply.integer(8), let part = reply.integer(8), let view = hosted[Int(truncatingIfNeeded: id)] else { continue }
            viewsInRaisedParts.append((Int(truncatingIfNeeded: part), view))
        }
    }
}
#endif

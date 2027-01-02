import Foundation
import LoomCore
import LoomCoreAnimationCA

typealias LoomMovingScroll = (id: AnyHashable, element: Element, layers: [CALayer], natives: [CALayer], origin: CGFloat)

extension LoomMacPageView: LoomRowMotionHost {
    package func rect(of element: Element) -> CGRect { element.frame }
    package func nativeView(for element: Element) -> LoomPlatformView? { nil }
    package func rowImage(of layers: [CALayer], in frame: CGRect, relativeTo root: CALayer) -> CGImage? {
        LoomLayerSnapshot.image(of: layers, in: frame, relativeTo: root, scale: root.contentsScale)
    }
    private func natives(in target: Value) -> [CALayer] {
        guard !slots.mounts.isEmpty, var inside = session.handle?.observe([.string("mediaInside"), target]) else { return [] }
        var layers: [CALayer] = []
        while let key = inside.integer(8) {
            if let mount = slots.mounts[key], mount.pin == 0, let layer = (mount.element.renderObject as? LoomNativeControl)?.view.layer { layers.append(layer) }
        }
        return layers
    }
    var movingScroll: LoomMovingScroll? {
        guard let page = session.handle, let scroll = LoomPageScroll(page), var reply = page.observe([.string("scrollInstance"), .null]), let instance = reply.count(),
              var place = page.observe([.string("scrollFrame"), .int(instance), .null, .double(0)]), let frame = place.rect() else { return nil }
        let element = Element.hostedLeaf(kind: .scroll, style: Style(), font: FontSpec(), foreground: nil, size: frame.size)
        element.adoptSlot(frame, under: nil)
        return (scroll.identity, element, display.layers(page: page.id, node: .max, ordinal: UInt32(instance)), natives(in: .int(Int(truncatingIfNeeded: scroll.identity))), scroll.rowMotionOrigin)
    }
    func layers(of element: Element) -> (drawn: [CALayer], natives: [CALayer])? {
        guard let page = session.handle, let row = element.renderObject as? LoomRowReference, var target = page.observe([.string("namedLayer"), .list(row.handle)]),
              let key = target.integer(8), let node = target.integer(4), let ordinal = target.integer(4) else { return nil }
        let layers = pins?.layers[key].map { [$0] } ?? display.layers(page: page.id, node: UInt32(node), ordinal: UInt32(ordinal))
        return (layers, natives(in: .int(Int(truncatingIfNeeded: key))))
    }
}

public extension LoomRowMotion {
    func begin(view: (any LoomPageView)?, removing: Set<AnyHashable> = [], reshaping: Set<AnyHashable> = [], rows: () -> [AnyHashable: Element]) {
        guard let view = view as? LoomMacPageView else { return begin(view: LoomMacPageView?.none, removing: removing, reshaping: reshaping) { _, _ in [:] } }
        begin(view, removing, reshaping, rows)
    }
    private func begin(_ view: LoomMacPageView, _ removing: Set<AnyHashable>, _ reshaping: Set<AnyHashable>, _ rows: () -> [AnyHashable: Element]) {
        begin(view: view, removing: removing, reshaping: reshaping) { view, root in
            Self.targets(rows, in: view, root: root, presented: true, keys: reshaping.isEmpty ? removing : nil)
        }
    }

    func end(_ motion: LoomRowMotionPlan, view: (any LoomPageView)?, rows: () -> [AnyHashable: Element]) {
        guard let view = view as? LoomMacPageView else { return end(motion, view: LoomMacPageView?.none) { _, _ in [:] } }
        end(motion, view, rows)
    }
    private func end(_ motion: LoomRowMotionPlan, _ view: LoomMacPageView, _ rows: () -> [AnyHashable: Element]) {
        end(motion, view: view) { view, root in
            Self.targets(rows, in: view, root: root, presented: false, keys: motion.resizes ? nil : motion.fadeIn.union(motion.enterOffset.keys),
                         slide: motion.slides && !motion.resizes && !motion.follows)
        }
    }

    private static func targets(_ rows: () -> [AnyHashable: Element], in view: LoomMacPageView, root: CALayer, presented: Bool, keys: @autoclosure () -> Set<AnyHashable>?, slide: Bool = true) -> [AnyHashable: Target] {
        var targets: [AnyHashable: Target] = [:]
        var wanted: Set<AnyHashable>?
        if slide, let (id, scroll, layers, natives, origin) = view.movingScroll,
           var content = drawnTarget(of: scroll, view: view, root: root, presented: presented, shownBy: layers, natives: natives) {
            (wanted, content.holdsRows) = (keys(), true)
            content.movesTogether = presented && wanted?.isEmpty == true
            content.frame.origin.y += origin
            if !presented, !view.rowPinFollowers.isEmpty {
                content.followSlide = { slide in
                    for follower in view.rowPinFollowers { follower.view?.rowPins?.followRows(slide, at: origin) }
                }
            }
            targets[id] = content
        }
        if wanted?.isEmpty == true { return targets }
        let selected = wanted.map { keys in rows().filter { keys.contains($0.key) } } ?? rows()
        for (key, element) in selected {
            guard let shown = view.layers(of: element) else { continue }
            targets[key] = drawnTarget(of: element, view: view, root: root, presented: presented, shownBy: shown.drawn, natives: shown.natives)
        }
        return targets
    }
}

public extension LoomLayerSnapshot {
    @_disfavoredOverload static func image(of layer: LoomHostLayer, native: (scale: CGFloat, space: CGColorSpace)? = nil) -> CGImage? {
        layer.appKitLayer.flatMap { image(of: $0, native: native) }
    }
}

public extension LoomPageView {
    func setPointerCursor(_ name: ((CGPoint) -> String?)?) { pointerCursor = name.map { find in { find($0).flatMap(LoomHostCursor.named) } } }
}

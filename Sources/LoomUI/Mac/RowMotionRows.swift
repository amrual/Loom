import Foundation
import LoomCore
import LoomCoreAnimationCA

typealias LoomMovingScroll = (id: AnyHashable, frame: CGRect, layers: [CALayer], natives: [CALayer], origin: CGFloat)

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
    func movingScroll(removing: Bool = false, previous: LoomRowMotion? = nil) -> LoomMovingScroll? {
        guard let page = session.handle, var reply = page.observe([.string("scrollView"), .null, .string("rowMotion")]),
              let id = reply.integer(8), let instance = reply.integer(4), let frame = reply.rect(), let origin = reply.double() else { return nil }
        return (id, frame, display.layers(page: page.id, node: removing || previous?.captured[id]?.drawnFrames.isEmpty == false ? .max - 3 : .max, ordinal: UInt32(instance)), natives(in: .int(Int(truncatingIfNeeded: id))), CGFloat(origin))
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
        begin(view: view as? LoomMacPageView, removing: removing, reshaping: reshaping) { view, root in
            Self.targets(rows, in: view, root: root, presented: true, keys: reshaping.isEmpty ? removing : nil, removing: !removing.isEmpty)
        }
    }

    func end(_ motion: LoomRowMotionPlan, view: (any LoomPageView)?, rows: () -> [AnyHashable: Element]) {
        end(motion, view: view as? LoomMacPageView) { view, root in
            Self.targets(rows, in: view, root: root, presented: false, keys: motion.resizes ? nil : motion.fadeIn.union(motion.enterOffset.keys),
                         previous: self, slide: motion.slides && !motion.resizes && !motion.follows)
        }
    }

    private static func targets(_ rows: () -> [AnyHashable: Element], in view: LoomMacPageView, root: CALayer, presented: Bool, keys: @autoclosure () -> Set<AnyHashable>?, removing: Bool = false, previous: LoomRowMotion? = nil, slide: Bool = true) -> [AnyHashable: Target] {
        var targets: [AnyHashable: Target] = [:]
        var wanted: Set<AnyHashable>?
        if slide, let (id, scroll, layers, natives, origin) = view.movingScroll(removing: removing, previous: previous),
           var content = drawnTarget(frame: scroll, layerless: true, root: root, presented: presented, shownBy: layers, natives: natives) {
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
            targets[key] = drawnTarget(frame: element.frame, layerless: element.kind == .scroll || !element.needsLayer, root: root, presented: presented, shownBy: shown.drawn, natives: shown.natives)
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

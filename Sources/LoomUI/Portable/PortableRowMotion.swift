#if LOOM_PORTABLE
import CLoomBridge
import Foundation
import LoomGeometry
import LoomCore
import LoomCoreAnimation
import LoomNavigation

public final class LoomRowMotion {
    public typealias Policy = LoomRowMotionPolicy

    public var policy: Policy
    private var batch = LoomRowBatch()
    private var captured: [AnyHashable: LoomRowCapture] = [:]
    private var ghosts: [AnyHashable: (drawn: AnyObject?, hosted: SimpleLayer?)] = [:]
    private var fading: [AnyHashable: SimpleLayer] = [:]
    private var pending = LoomRowMotionPlan()
    private var drawnGhostUntil = -Double.infinity

    public init(policy: Policy) { self.policy = policy }

    public var isActive: Bool { batch.depth > 0 }

    public func begin(view: (any LoomPageView)?, removing: Set<AnyHashable> = [], reshaping: Set<AnyHashable> = [], rows: () -> [AnyHashable: Element]) {
        batch.update(LoomBeginRows)
        guard batch.capture else { return }
        forget()
        guard let view = view as? LoomView, view.window != nil else { return }
        LoomHostMotion.timeline.advance(to: LoomHostMotion.now())
        let rows = rows().filter { !LoomRowMotionRuntimePlan.isRowLifted($0.value, isLifted: view.isLifted) }
        captured = Dictionary(uniqueKeysWithValues: rows.map { id, row in (id, view.rowCapture(of: row, reshapes: reshaping.contains(id))) })
        guard !removing.isEmpty else { return }
        for id in removing {
            guard let row = rows[id] else { continue }
            let hosted = view.hostedViews(in: row)
            ghosts[id] = (view.surface.ghost(of: row), view.hostedGhost(of: hosted, in: view.surface.shownFrame(of: row).frame))
        }
    }

    public func end(_ motion: LoomRowMotionPlan, view: (any LoomPageView)?, rows: () -> [AnyHashable: Element]) {
        pending.merge(motion)
        batch.update(LoomEndRows, motion: !pending.isEmpty, fading: !fading.isEmpty || LoomHostMotion.now() < drawnGhostUntil)
        guard batch.finish else { return }
        defer { forget() }
        guard batch.animate || batch.clear, let view = view as? LoomView, view.window != nil else { return }
        let motion = pending, surface = view.surface
        let rows = rows().filter { !LoomRowMotionRuntimePlan.isRowLifted($0.value, isLifted: view.isLifted) }
        if batch.clear {
            surface.removeGhosts(Set(rows.keys))
            for id in rows.keys { fading.removeValue(forKey: id)?.removeFromSuperlayer() }
            guard batch.animate else { return }
        }
        let held = motion.anchor.flatMap { anchor in rows[anchor].flatMap { row in captured[anchor]?.heldShift(to: view.rect(of: row), drawnBy: row.needsLayer ? nil : view.drawnParts(of: row), settled: view.rect) } } ?? 0
        var slides: [(part: Element, offset: CGPoint)] = []
        var parts: [LoomRowPart] = []
        for (id, element) in rows {
            let previous = captured[id], drawn = previous == nil ? [] : view.drawnParts(of: element)
            let natives = view.hostedViews(in: element)
            parts.removeAll(keepingCapacity: true)
            parts.reserveCapacity(drawn.count + natives.count)
            for part in drawn {
                var layer = LoomRowPart()
                layer.before = LoomControlRect(previous?.drawnFrames[ObjectIdentifier(part)])
                layer.after = LoomControlRect(view.rect(of: part))
                parts.append(layer)
            }
            for hosted in natives {
                var layer = LoomRowPart()
                layer.native = true
                layer.before = LoomControlRect(previous?.nativeFrames[ObjectIdentifier(hosted)])
                layer.after = LoomControlRect(view.settledFrame(of: hosted))
                layer.dx = Double(hosted.slid?.x ?? 0)
                parts.append(layer)
            }
            let step = policy.step(of: id, in: motion, captured: previous, target: view.rect(of: element), hosted: false, down: 1, held: held, parts: &parts)
            guard step.moves || step.fades || step.clips else { continue }
            surface.moveRow(element, by: step.moves ? CGPoint(x: 0, y: step.distance) : nil, fades: step.fades,
                            from: step.clips ? step.clipFrom.height : nil, duration: policy.duration, curve: policy.preset)
            func animated(_ part: Element) -> Bool { part.style.animation > 0 }
            for (index, part) in drawn.enumerated() {
                let track = parts[index]
                if track.path == LoomRowDrawn, !animated(part) { slides.append((part, CGPoint(x: track.dx, y: track.dy))) }
                if step.holdsParts, let previous {
                    view.rowParts(shift: { _ in held }).hold(part, start: track.innerStart, end: track.innerEnd, captured: previous.inner, movesItself: animated) { slides.append(($0, CGPoint(x: 0, y: $2))) }
                }
            }
            for (index, hosted) in natives.enumerated() {
                let track = parts[drawn.count + index]
                hosted.ride(from: step.moves ? CGPoint(x: track.dx, y: track.dy) : nil, fades: step.fades, along: policy)
            }
        }
        let moving = surface.movingParts(slides.map(\.part))
        for (part, offset) in slides where !moving.contains(ObjectIdentifier(part)) {
            surface.moveRow(part, by: offset, fades: false, from: nil, duration: policy.duration, curve: policy.preset)
        }
        for (id, ghost) in ghosts {
            batch.update(LoomFadeGhost, present: rows[id] != nil, fadeOut: motion.fadeOut.contains(id))
            guard batch.ghost, let frame = captured[id]?.frame else { continue }
            if let drawn = ghost.drawn {
                drawnGhostUntil = max(drawnGhostUntil, LoomHostMotion.now() + policy.duration)
                surface.fade(drawn, as: id, in: frame, duration: policy.duration)
            }
            if let hosted = ghost.hosted { fade(hosted, as: id, over: view) }
        }
    }

    private func fade(_ ghost: SimpleLayer, as id: AnyHashable, over view: LoomView) {
        fading.updateValue(ghost, forKey: id)?.removeFromSuperlayer()
        view.layer?.addSublayer(ghost)
        ghost.animateAlpha(from: 1, to: 0, duration: policy.duration) { [weak self, weak ghost] _ in
            ghost?.removeFromSuperlayer()
            if let self, self.fading[id] === ghost { self.fading[id] = nil }
        }
    }

    private func forget() { (captured, ghosts, pending) = ([:], [:], LoomRowMotionPlan()) }

    @_spi(LoomDesktop) public static func cancelEntrance(of element: Element, in view: LoomView) {
        var cancelled = false
        func stop(_ host: LoomHostView) {
            if host.isSliding || host.isFading { cancelled = true }
            host.stopSliding()
            host.stopFading()
        }
        view.hostedViews(in: element).forEach(stop)
        if cancelled { LoomHostMotion.requestFrame(in: view.window, reason: 76) }
    }
}

private extension LoomRowMotionPolicy {
    func timing(_ name: String) -> LoomAnimationTiming { LoomCurve.timed(LoomTiming.parse(.string(name)) ?? .named(name), duration: duration, delay: 0) }
}

private extension LoomView {
    func hostedViews(in row: Element) -> [LoomHostView] {
        LoomRowLayers.hosted(in: row, outside: [], parent: \.superview, layer: rowHost).filter { $0.superview === self }
    }

    func settledFrame(of hosted: LoomHostView) -> CGRect { element(mounting: hosted).map(rect) ?? hosted.frame }

    func hostedGhost(of views: [LoomHostView], in frame: CGRect) -> SimpleLayer? {
        let ghost = SimpleLayer()
        ghost.zPosition = 1
        for hosted in views where !hosted.isHidden {
            let clips = hosted.shownClips, whole = hosted.shownFrame, shown = whole.intersection(clips.viewport ?? whole).intersection(frame)
            guard !shown.isEmpty, let picture = hosted.picture(in: CGRect(origin: .zero, size: hosted.playedFrame.size)) else { continue }
            var layer = SimpleLayer(frame: whole)
            (layer.contents, layer.opacity) = (picture, Float(hosted.shownOpacity))
            (layer.cornerRadius, layer.maskedCorners, layer.masksToBounds) = (hosted.cornerRadius, hosted.maskedCorners, hosted.masksToBounds)
            func cut(to card: CGRect, _ corners: LoomCornerGeometry? = nil) {
                let outer = SimpleLayer(frame: card)
                outer.masksToBounds = true
                if let corners {
                    let shape = LoomShapeLayer()
                    (shape.frame, shape.path) = (outer.bounds, LoomShapePath(rounded: outer.bounds, corners: corners))
                    outer.mask = shape
                }
                layer.frame = layer.frame.offsetBy(dx: -card.minX, dy: -card.minY)
                outer.addSublayer(layer)
                layer = outer
            }
            if shown != whole { cut(to: shown) }
            for clip in clips.rounded where clip.cuts(shown) { cut(to: clip.rect, clip.corners) }
            ghost.addSublayer(layer)
        }
        return ghost.sublayers == nil ? nil : ghost
    }

    func partsInside(_ element: Element) -> [Element] { element.kind == .fits ? element.chosenAlternative.map { [$0] } ?? [] : element.layoutChildren }
    func drawnParts(of element: Element) -> [Element] { element.needsLayer ? [element] : partsInside(element).flatMap(drawnParts) }
    func rowParts(shift: @escaping (Element) -> CGFloat) -> LoomRowInnerMotion<Element> { LoomRowInnerMotion(children: partsInside, top: { self.rect(of: $0).minY + shift($0) }) }

    func rowCapture(of row: Element, reshapes: Bool) -> LoomRowCapture {
        let shown = surface.shownFrame(of: row), layers = drawnParts(of: row)
        var inner: [ObjectIdentifier: CGFloat] = [:]
        if reshapes { layers.forEach { rowParts(shift: { self.surface.rowShift(of: $0).y }).capture($0, into: &inner) } }
        func carried(_ frame: CGRect, by shift: CGPoint?) -> CGRect { frame.offsetBy(dx: shift?.x ?? 0, dy: shift?.y ?? 0) }
        let drawn = layers.filter { LoomRowMotionRuntimePlan.shouldCaptureDrawnLayer(isLayerless: !row.needsLayer, isFirst: $0 === row) }.map { (ObjectIdentifier($0), carried(rect(of: $0), by: surface.rowShift(of: $0))) }
        let natives = hostedViews(in: row).map { (ObjectIdentifier($0), carried(settledFrame(of: $0), by: $0.slid)) }
        return LoomRowCapture(frame: shown.frame, wasClipping: shown.isClipped, drawnFrames: Dictionary(uniqueKeysWithValues: drawn), nativeFrames: Dictionary(uniqueKeysWithValues: natives), inner: inner)
    }
}

public extension LoomPageView {
    func pinRows(to page: (any LoomPageView)?) {
        guard let view = self as? LoomView else { return }
        let source = page as? LoomView
        view.rowPinSource?.rowPinFollowers.remove(view)
        view.rowPinSource = source
        source?.rowPinFollowers.insert(view)
        view.surface.pinRows(of: source?.surface)
    }

    func holdRowPins() { (self as? LoomView)?.surface.holdRowPins() }
    func releaseRowPins(_ policy: LoomRowMotionPolicy?) { (self as? LoomView)?.surface.releaseRowPins(duration: policy?.duration ?? 0, timing: .named(policy?.preset ?? "easeOut")) }

    func slideViewport(by offset: CGFloat, duration: Double, timing: LoomTiming) {
        guard offset != 0, let view = self as? LoomView else { return }
        view.slide(from: CGPoint(x: 0, y: view.shownFrame.minY - view.frame.minY + offset), .timed(timing, duration: duration, delay: 0), completion: nil)
    }
}

private extension LoomHostView {
    func ride(from offset: CGPoint?, fades: Bool, along policy: LoomRowMotionPolicy) {
        if let offset {
            stopSliding()
            if max(abs(offset.x), abs(offset.y)) > 0.25 { slide(from: offset, policy.timing(policy.preset), completion: nil) }
        }
        if fades { fade(from: 0, to: Double(alphaValue), policy.timing("easeOut"), completion: nil) }
    }
}
#endif

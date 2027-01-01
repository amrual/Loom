#if LOOM_PORTABLE
import Foundation
import LoomApp; import LoomCore
import LoomCoreAnimation
import LoomGeometry
import LoomNavigation

public final class LoomViewLayer: SimpleLayer {
    private unowned let view: LoomHostView
    var slotPose: LoomTransform3D?
    fileprivate var placedSlot: LoomTransform? {
        slotPose.map { LoomTransform(a: $0.m11, b: $0.m12, c: $0.m21, d: $0.m22, tx: $0.m41, ty: $0.m42) }
    }

    fileprivate init(_ view: LoomHostView) {
        self.view = view
        super.init()
        keeper = view
        cornerCurve = .continuous
        view.pose = { [weak self] in
            guard let self, self.slotPose != nil || self.runs != nil || self.keyframes != nil || self.press != nil || self.isConcealed || self.isBackfaceHidden || !self.placedTransform.isIdentity else { return nil }
            let transforms = self.cullsBackface || self.runs?.pose.shows(.transform) == true
            let own = self.restingFrame, frame = self.runFrame, t = self.placedTransform
            let played = self.keyframes?.pose ?? .init(), pressed = self.press?.pose ?? .init()
            let moved = Self.transformed(frame, anchor: transforms ? self.anchorPoint : .zero, t)
            let cx = own.minX + own.width / 2, cy = own.minY + own.height / 2
            var x = moved.minX + moved.width / 2 - cx + played.offset.x + pressed.offset.x, y = moved.minY + moved.height / 2 - cy + played.offset.y + pressed.offset.y
            var sx = (transforms ? hypot(t.a, t.b) : 1) * played.scale.width * pressed.scale.width, sy = (transforms ? hypot(t.c, t.d) : 1) * played.scale.height * pressed.scale.height
            if let slot = self.placedSlot { (x, y) = (slot.a * (cx + x) + slot.c * (cy + y) + slot.tx - cx, slot.b * (cx + x) + slot.d * (cy + y) + slot.ty - cy); (sx, sy) = (sx * abs(slot.a), sy * abs(slot.d)) }
            let opacity = self.isConcealed || self.isBackfaceHidden ? 0 : self.playedOpacity, content = self.shownContent
            return LoomHostViewPose(opacity: opacity, offset: CGPoint(x: x, y: y), scale: CGSize(width: sx, height: sy), size: content == nil ? nil : frame.size, content: content)
        }
        view.windowChanged = { [weak self] in self?.syncHost() }
        view.sizeChanged = { [weak self] in self?.resizeSublayers(from: $0) }
        syncHost()
    }

    private struct Part { weak var item: AnyObject? }

    private var parts: [Part] = []

    private func arranged() -> [AnyObject] {
        let placed = Set(parts.compactMap { ($0.item as? LoomHostView).map(ObjectIdentifier.init) })
        var views = view.subviews[...]
        var items: [AnyObject] = parts.isEmpty && view is LoomView ? [self] : []
        for part in parts {
            if let child = part.item as? LoomHostView, child.superview === view {
                while let next = views.popFirst() {
                    items.append(next)
                    if placed.contains(ObjectIdentifier(next)) { break }
                }
            } else if let layer = part.item as? SimpleLayer, layer === self || layer.superlayer === self {
                items.append(layer)
            }
        }
        for child in views { items.append(child) }
        return items
    }

    override func stand(_ layer: SimpleLayer, at spot: Spot) {
        var items = arranged()
        let index = spot.index(count: items.count) { sibling in
            items.firstIndex { $0 === sibling || ($0 as? LoomHostView)?.madeLayer === sibling }
        }
        items.insert(layer, at: index)
        parts = items.map(Part.init)
    }

    fileprivate var paintedParts: (under: [SimpleLayer], over: [LoomPaintedPart]) {
        let items = arranged()
        parts = items.map(Part.init)
        let content = items.firstIndex { $0 === self }.map { $0 + 1 } ?? 0
        let over = items[content...].compactMap { item in (item as? LoomHostView).map(LoomPaintedPart.view) ?? (item as? SimpleLayer).map(LoomPaintedPart.layer) }
        return (inPaintOrder(items[..<content].compactMap { $0 === self ? nil : $0 as? SimpleLayer }, \.zPosition), inPaintOrder(over, \.zPosition))
    }

    private(set) var press: LoomLayerKeyframes?

    fileprivate func play(_ change: LoomPressScale, backingScale: CGFloat) {
        press?.cut()
        let ends = change.transforms(size: bounds.size, anchor: CGPoint(x: 0.5, y: 0.5), backingScale: backingScale)
        let player = LoomLayerKeyframes(for: LoomPressFeedback.springDuration, holds: change.to != 1, { elapsed in
            let rest = CGFloat(LoomPressFeedback.remaining(after: elapsed))
            func shown(_ part: (LoomTransform3D) -> CGFloat) -> CGFloat { part(ends.to) + (part(ends.from) - part(ends.to)) * rest }
            return LoomLayerKeyframes.Pose(offset: CGPoint(x: shown(\.m41), y: shown(\.m42)), scale: CGSize(width: shown(\.m11), height: shown(\.m22)))
        }, completion: nil, changed: { [weak self] in self?.redraw() }, ended: { [weak self] in
            self?.press = nil
            self?.redraw()
        })
        player.layer = self
        press = player
        LoomHostMotion.play(player)
    }

    private func syncHost() { shownIn = view.window == nil ? nil : view }

    public override var opacity: Float { get { Float(view.alphaValue) } set { view.alphaValue = CGFloat(newValue) } }
    public override var masksToBounds: Bool { get { view.masksToBounds } set { view.masksToBounds = newValue } }
    public override var cornerRadius: CGFloat { get { view.cornerRadius } set { view.cornerRadius = newValue } }
    public override var maskedCorners: CACornerMask { get { view.maskedCorners } set { view.maskedCorners = newValue } }
    public override var isHidden: Bool { get { view.isHidden } set { view.isHidden = newValue } }
    public override var backgroundColor: LoomColor? { get { view.backgroundColor } set { view.backgroundColor = newValue ?? .clear } }
    public override var bounds: CGRect { get { view.bounds } set { view.setFrameSize(newValue.size) } }

    public override var position: CGPoint {
        get { CGPoint(x: view.frame.minX + anchorPoint.x * view.frame.width, y: view.frame.minY + anchorPoint.y * view.frame.height) }
        set { view.setFrameOrigin(CGPoint(x: newValue.x - anchorPoint.x * view.frame.width, y: newValue.y - anchorPoint.y * view.frame.height)) }
    }

    override var ownWindow: LoomViewWindow? { view.window }
    override var slid: CGPoint? { view.slid }
    override var restingFrame: CGRect { CGRect(origin: view.frame.origin, size: view.playedFrame.size) }
    override var faded: Double? { view.isFading ? view.shownOpacity : nil }

    public override func animateAlpha(from: CGFloat, to: CGFloat, duration: Double, timingFunction: LoomStageCurve = .easeOut, removeOnCompletion: Bool = true, completion: ((Bool) -> Void)? = nil) {
        runs?.remove("opacity")
        view.showFade(from: Double(from), to: Double(to), LoomAnimationTiming(kind: timingFunction.kind, duration: duration, delay: 0), completion: removeOnCompletion ? completion : { [weak self] finished in
            if finished { self?.opacity = Float(to) }
            completion?(finished)
        })
    }

    override func stopOwnMotion(forKey key: String) {
        switch key {
        case "position": view.stopSliding()
        case "bounds": view.stopGrowing()
        case "opacity": view.stopFading()
        default: break
        }
    }

    override func redraw(_ reason: UInt32 = 74) { if view.window != nil { LoomHostMotion.requestFrame(in: view.window, reason: reason == 73 ? 74 : reason) } }
}

public enum LoomPaintedPart {
    case view(LoomHostView), layer(SimpleLayer)

    public var zPosition: CGFloat {
        switch self {
        case let .view(view): return view.madeLayer?.zPosition ?? 0
        case let .layer(layer): return layer.zPosition
        }
    }
}

@_spi(LoomDesktop) public extension LoomView {
    private var pressPose: LoomLayerKeyframes.Pose? { (backing as? LoomViewLayer)?.press?.pose }

    var pressScale: CGFloat { pressPose?.scale.width ?? 1 }

    func press(_ change: LoomPressScale) { (layer as? LoomViewLayer)?.play(change, backingScale: window?.backingScaleFactor ?? 1) }

    func placeBeforePress(_ point: CGPoint) -> CGPoint {
        guard let press = pressPose else { return point }
        let middle = CGPoint(x: bounds.midX, y: bounds.midY)
        return CGPoint(x: middle.x + (point.x - middle.x) * press.scale.width + press.offset.x, y: middle.y + (point.y - middle.y) * press.scale.height + press.offset.y)
    }
}

public extension LoomHostView {
    var layer: SimpleLayer? {
        if let known = madeLayer { return known }
        let layer = LoomViewLayer(self)
        backing = layer
        return layer
    }

    var wantsLayer: Bool {
        get { self is LoomView || madeLayer != nil }
        set { if newValue { _ = layer } }
    }

    var paintedSubviews: [LoomHostView] { inPaintOrder(subviews) { $0.madeLayer?.zPosition ?? 0 } }

    var paintedOverlays: [SimpleLayer] { (backing as? LoomViewLayer)?.paintedSublayers ?? [] }

    var paintedParts: (under: [SimpleLayer], over: [LoomPaintedPart]) {
        guard let layer = backing as? LoomViewLayer, layer.sublayers?.isEmpty == false else { return ([], paintedSubviews.map(LoomPaintedPart.view)) }
        return layer.paintedParts
    }

    var paintedPicture: (image: LoomPixelImage, frame: CGRect, tint: LoomColor?)? {
        guard let layer = backing as? LoomViewLayer, layer.picture != nil else { return nil }
        return layer.paintedPicture
    }

    var contentsFade: LoomContentsFade? { (backing as? LoomViewLayer)?.contentsFade }

    var isAppearing: Bool { alphaValue > 0 && (isFading || (backing as? LoomViewLayer)?.keyframes?.isOver == false || madeLayer?.runs?.id(for: "popoverOpacity") != nil) }

    var shownClips: (viewport: CGRect?, rounded: [LoomRoundedClip]) {
        let clips = placedClips
        guard let cut = (backing as? LoomViewLayer)?.maskClip?.placed(at: shownFrame.origin, scale: shownScale) else { return clips }
        return (clips.viewport?.intersection(cut.rect) ?? cut.rect, clips.rounded + [cut])
    }

    private var placedClips: (viewport: CGRect?, rounded: [LoomRoundedClip]) {
        let followed = (backing as? LoomViewLayer)?.placedSlot
        if followed == nil, clipLag == nil, let slid, let clips = (superview as? LoomView)?.clips(of: self, slid: slid) { return clips }
        guard let followed else { return lagging(viewport, roundedClips) }
        let turn = CGAffineTransform(a: followed.a, b: followed.b, c: followed.c, d: followed.d, tx: followed.tx, ty: followed.ty)
        let place = { (rect: CGRect) in rect.applying(turn) }
        return lagging(followed.b == 0 && followed.c == 0 ? viewport.map(place) : viewport, roundedClips.map { $0.moved(to: place($0.rect)) })
    }

    private func lagging(_ viewport: CGRect?, _ rounded: [LoomRoundedClip]) -> (viewport: CGRect?, rounded: [LoomRoundedClip]) {
        guard let lag = clipLag, let travel, let longest = lag.travel.indices.max(by: { abs(lag.travel[$0]) < abs(lag.travel[$1]) }) else { return (viewport, rounded) }
        let along = travel[longest] / lag.travel[longest], part = along.isFinite ? along : 0
        return (viewport.map { lag.viewport?.shown($0, part) ?? $0 },
                lag.rounded.count == rounded.count ? zip(rounded, lag.rounded).map { $0.moved(to: $1.shown($0.rect, part)) } : [])
    }
}

extension LoomHostView {
    var madeLayer: SimpleLayer? { (self as? LoomLayerView)?.hosted ?? (backing as? LoomViewLayer) }

    func stopFollowing() {
        (madeLayer as? LoomViewLayer)?.slotPose = nil
    }

    func glide(_ slides: Bool = true, _ move: () -> Void) {
        let left = lagging(viewport, roundedClips), posed = pose
        pose = nil
        move()
        pose = pose ?? posed
        guard slides, clipLag == nil, let travel, left.viewport?.isNull != true, viewport?.isNull != true else { return }
        let page = left.viewport.flatMap { left in viewport.map { LoomClipLag(from: left, to: $0) } }
        clipLag = (page, left.rounded.count == roundedClips.count ? zip(left.rounded, roundedClips).map { LoomClipLag(from: $0.rect, to: $1.rect) } : [], travel)
    }
}
#endif

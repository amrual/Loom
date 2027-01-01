#if LOOM_PORTABLE
import Foundation
import LoomApp; import LoomCore
import LoomCoreAnimation
import LoomNavigation

public enum LoomLayerGravity: UInt32 { case resize, center, resizeAspect, resizeAspectFill }

public enum LoomLayerFilter { case linear, nearest }

public struct LoomLayerAutoresizingMask: OptionSet, Sendable {
    public let rawValue: Int
    public init(rawValue: Int) { self.rawValue = rawValue }
    public static let layerMinXMargin = LoomLayerAutoresizingMask(rawValue: 1)
    public static let layerWidthSizable = LoomLayerAutoresizingMask(rawValue: 2)
    public static let layerMaxXMargin = LoomLayerAutoresizingMask(rawValue: 4)
    public static let layerMinYMargin = LoomLayerAutoresizingMask(rawValue: 8)
    public static let layerHeightSizable = LoomLayerAutoresizingMask(rawValue: 16)
    public static let layerMaxYMargin = LoomLayerAutoresizingMask(rawValue: 32)
}

open class SimpleLayer: LoomHostLayer {
    public struct EdgeMask: OptionSet, Sendable {
        public static let all = EdgeMask(rawValue: 1)
        public let rawValue: Int
        public init(rawValue: Int) { self.rawValue = rawValue }
    }

    public enum CornerCurve { case circular, continuous }

    public static var screenScale: CGFloat = 2
    public private(set) weak var superlayer: SimpleLayer?
    weak var hostedMount: LoomMountedLayer?
    public private(set) var sublayers: [SimpleLayer]?
    weak var keeper: LoomHostView?
    weak var shownIn: LoomHostView? { didSet { if (shownIn == nil) != (oldValue == nil) { hierarchyChanged() } } }
    public var hostView: LoomHostView? { shownIn ?? superlayer?.hostView }
    var shownWindow: LoomViewWindow? { hostView?.window ?? masked?.hostView?.window }
    public var didExitHierarchy: (() -> Void)?
    public private(set) var isInHierarchy = false

    open var position = CGPoint.zero { didSet { if position != oldValue, !isInlinePlane { placed(109) } } }
    var isInlinePlane = false, inlineVisible = true
    package var inlineTexture: (picture: AnyObject, update: (SimpleLayer) -> Bool)?
    open var anchorPoint = CGPoint(x: 0.5, y: 0.5) { didSet { if anchorPoint != oldValue { changed(282) } } }
    open var bounds = CGRect.zero {
        didSet {
            guard bounds != oldValue else { return }
            if bounds.size != oldValue.size {
                resizeSublayers(from: oldValue.size)
                layoutSublayers()
            }
            placed(110)
        }
    }
    open var isHidden = false { didSet { if isHidden != oldValue { changed(283) } } }
    open var opacity: Float = 1 { didSet { if opacity != oldValue { changed(284) } } }
    open var cornerRadius: CGFloat = 0 { didSet { if cornerRadius != oldValue { changed(285) } } }
    open var maskedCorners = CACornerMask.all { didSet { if maskedCorners != oldValue { changed(286) } } }
    open var masksToBounds = false { didSet { if masksToBounds != oldValue { changed(287) } } }
    open var backgroundColor: LoomColor? { didSet { if backgroundColor != oldValue { changed(288) } } }
    open var contents: Any? {
        didSet {
            if runs == nil, let picture, picture === oldValue as AnyObject? { return }
            defer { didChangeContents?() }
            if contents == nil { enlarged = nil }
            bump()
            guard !holders.contains(where: { $0.isHidden || ($0.superlayer?.isInlinePlane == true && $0.shownOpacity == 0) }) else { return }
            if isInHierarchy, let slot = holders.first(where: { $0.superlayer?.isInlinePlane == true }), slot.inlineTexture?.update(slot) == true || slot.superlayer?.inlineVisible == false { return }
            let time = LoomHostMotion.now(), isSlow = time - pictured >= 0.015
            pictured = time
            if replaced { return }
            if !isSlow || !isInHierarchy || LoomWindowFrames.driving(movesIn)?.brings({ [weak self] in self?.redraw(108) }) != true { redraw(108) }
        }
    }
    package var updatePicture: ((SimpleLayer) -> Bool)?
    private func placed(_ reason: UInt32) { bump(); if !replaced { redraw(reason) } }
    private var replaced: Bool { isInHierarchy && runs == nil && updatePicture?(self) == true }
    private var pictured = -Double.infinity
    public var didChangeContents: (() -> Void)?
    public var contentsFade: LoomContentsFade? { runs?.pose.arrival }
    open var contentsGravity = LoomLayerGravity.resize { didSet { if contentsGravity != oldValue { changed(289) } } }
    open var contentsScale: CGFloat = SimpleLayer.screenScale { didSet { if contentsScale != oldValue { changed(290) } } }
    public var contentsTint: LoomColor? { didSet { if contentsTint != oldValue { changed(291) } } }
    open var mask: SimpleLayer? {
        didSet {
            guard mask !== oldValue else { return }
            oldValue?.masked = nil
            mask?.masked = self
            if isAttached { mask?.playRuns() }
            changed(292)
        }
    }
    private weak var masked: SimpleLayer?
    public var borderWidth: CGFloat = 0 { didSet { if borderWidth != oldValue { changed(293) } } }
    public var borderColor: LoomColor? = .black { didSet { if borderColor != oldValue { changed(294) } } }
    public var magnificationFilter = LoomLayerFilter.linear { didSet { if magnificationFilter != oldValue { filterChanged() } } }
    public var minificationFilter = LoomLayerFilter.linear { didSet { if minificationFilter != oldValue { filterChanged() } } }
    public var isGeometryFlipped = false { didSet { if isGeometryFlipped != oldValue { changed(295) } } }
    public var autoresizingMask: LoomLayerAutoresizingMask = []
    public var name: String?
    var runs: LoomLayerRuns?
    var animationPlayer: LoomLayerRuns {
        if let runs { return runs }
        let player = LoomLayerRuns(self)
        runs = player
        bump(pixels: false)
        return player
    }
    var flat: LoomFlatLayer?
    var ring: (look: LoomBorderLook, image: LoomPixelImage)?
    private var enlarged: (source: LoomPixelImage, size: CGSize, scale: CGFloat, image: LoomPixelImage)?
    public var isOpaque = false
    var isHeldFromCapture = false
    public var cornerCurve = CornerCurve.circular { didSet { if cornerCurve != oldValue { bump() } } }
    public var loomContinuousCorners: Bool { get { cornerCurve == .continuous } set { cornerCurve = newValue ? .continuous : .circular } }
    public var compositingFilter: String? { didSet { if compositingFilter != oldValue { bump() } } }
    open var zPosition: CGFloat = 0 { didSet { if zPosition != oldValue { changed(296) } } }
    public private(set) var affineTransform = LoomTransform.identity
    var cullsBackface = false { didSet { if cullsBackface != oldValue { changed(297) } } }
    public var edgeAntialiasingMask = EdgeMask.all { didSet { if edgeAntialiasingMask != oldValue { changed(298) } } }

    public init() {}

    public init(frame: CGRect) { self.frame = frame }

    public init(layer: Any) {
        guard let layer = layer as? SimpleLayer else { return }
        (position, anchorPoint, bounds, isHidden, opacity) = (layer.position, layer.anchorPoint, layer.bounds, layer.isHidden, layer.opacity)
        (cornerRadius, masksToBounds, backgroundColor, contents) = (layer.cornerRadius, layer.masksToBounds, layer.backgroundColor, layer.contents)
        maskedCorners = layer.maskedCorners
        (contentsGravity, contentsScale, contentsTint) = (layer.contentsGravity, layer.contentsScale, layer.contentsTint)
        (zPosition, affineTransform, isHeldFromCapture) = (layer.zPosition, layer.affineTransform, layer.isHeldFromCapture)
        (borderWidth, borderColor, magnificationFilter) = (layer.borderWidth, layer.borderColor, layer.magnificationFilter)
        (isGeometryFlipped, autoresizingMask) = (layer.isGeometryFlipped, layer.autoresizingMask)
        (minificationFilter, edgeAntialiasingMask) = (layer.minificationFilter, layer.edgeAntialiasingMask)
    }

    open func setAffineTransform(_ transform: LoomTransform) {
        guard transform != affineTransform else { return }
        affineTransform = transform
        runs?.turn(transform)
        changed(299)
    }
    #if canImport(CoreGraphics)
    @_disfavoredOverload public final func setAffineTransform(_ transform: CGAffineTransform) {
        setAffineTransform(LoomTransform(a: transform.a, b: transform.b, c: transform.c, d: transform.d, tx: transform.tx, ty: transform.ty))
    }
    #endif

    package static func wholePixels(_ rect: CGRect, _ scale: CGFloat) -> CGRect {
        let edge = { ($0 * scale - 1 / 256).rounded() / scale }, x = edge(rect.minX), y = edge(rect.minY)
        return CGRect(x: x, y: y, width: edge(rect.minX + rect.width) - x, height: edge(rect.minY + rect.height) - y)
    }

    public func presentation() -> SimpleLayer? {
        let shown = SimpleLayer(layer: self)
        (shown.affineTransform, shown.opacity) = (.identity, Float(shownOpacity))
        (shown.frame, shown.bounds.origin) = (shownFrame, playedBounds?.origin ?? bounds.origin)
        (shown.cornerRadius, shown.backgroundColor) = (shownCornerRadius, shownBackground)
        return shown
    }

    public var paintedSublayers: [SimpleLayer] { inPaintOrder(sublayers ?? []) { $0.zPosition } }

    deinit { runs?.removeAll() }

    public var frame: CGRect {
        get { CGRect(x: position.x - anchorPoint.x * bounds.width, y: position.y - anchorPoint.y * bounds.height, width: bounds.width, height: bounds.height) }
        set {
            bounds.size = newValue.size
            position = CGPoint(x: newValue.minX + anchorPoint.x * newValue.width, y: newValue.minY + anchorPoint.y * newValue.height)
        }
    }

    public var picture: LoomPixelImage? {
        if let played = runs?.pose.contents { return played }
        #if canImport(CoreGraphics)
        guard let contents, CFGetTypeID(contents as CFTypeRef) == LoomPixelImage.typeID else { return nil }
        return (contents as! LoomPixelImage)
        #else
        return contents as? LoomPixelImage
        #endif
    }

    private func placement(_ picture: LoomPixelImage) -> (frame: CGRect, nearest: Bool) {
        let size = runFrame.size, unit = contentsScale > 0 ? contentsScale : 1, w = CGFloat(picture.width) / unit, h = CGFloat(picture.height) / unit
        let k = contentsGravity == .center ? 1 : contentsGravity == .resizeAspect ? CGFloat.minimum(size.width / w, size.height / h) : CGFloat.maximum(size.width / w, size.height / h)
        let frame = !(w > 0 && h > 0) || contentsGravity == .resize ? CGRect(origin: .zero, size: size) : CGRect(x: (size.width - w * k) / 2, y: (size.height - h * k) / 2, width: w * k, height: h * k)
        return (frame, CGFloat(picture.width) > frame.size.width * Self.screenScale ? minificationFilter == .nearest : magnificationFilter == .nearest)
    }

    public var pictureFrame: CGRect? { picture.map { placement($0).frame } }

    var drawsItself: Bool { false }

    var stencil: (image: LoomPixelImage, layer: SimpleLayer)? {
        guard contents == nil, !drawsItself, shownBackground != nil, shownBorderWidth == 0, sublayers?.isEmpty != false else { return nil }
        guard let mask, mask.mask == nil, mask.sublayers?.isEmpty != false, mask.shownOpacity == 1, mask.placedTransform.isIdentity,
              let image = mask.picture else { return nil }
        return (image, mask)
    }

    var drawnContent: (image: LoomPixelImage, frame: CGRect)? { nil }

    public var paintedPicture: (image: LoomPixelImage, frame: CGRect, tint: LoomColor?)? {
        if let stencil, let frame = stencil.layer.pictureFrame {
            return (stencil.image, frame.offsetBy(dx: stencil.layer.runFrame.minX, dy: stencil.layer.runFrame.minY), shownBackground)
        }
        if let drawn = drawnContent { return (drawn.image, drawn.frame, nil) }
        guard let picture else { return nil }
        let place = placement(picture), frame = place.frame
        if place.nearest, let sharp = sharpened(picture, to: frame.size) { return (sharp, frame, contentsTint) }
        return (picture, frame, contentsTint)
    }

    public var paintedFill: LoomColor? { stencil == nil ? shownBackground : nil }

    private func filterChanged() { enlarged = nil; changed(300) }

    private func sharpened(_ picture: LoomPixelImage, to size: CGSize) -> LoomPixelImage? {
        let scale = Self.screenScale
        if let known = enlarged, known.source === picture, known.size == size, known.scale == scale { return known.image }
        enlarged = LoomLayerRaster.magnified(picture, size: size, scale: scale).map { (picture, size, scale, $0) }
        return enlarged?.image
    }

    var keyframes: LoomLayerKeyframes? { didSet { bump() } }
    var concealed: [String: TimeInterval] = [:] { didSet { if concealed != oldValue { changed(301) } } }
    var isConcealed: Bool { !concealed.isEmpty && concealed.values.contains { $0 > LoomHostMotion.now() } }

    var slid: CGPoint? { nil }
    var restingFrame: CGRect { frame }
    var faded: Double? { nil }
    func stopOwnMotion(forKey key: String) {}
    var playedOpacity: Double? { played(.opacity, over: CGFloat(opacity), keyframed: keyframes?.pose.opacity, in: 0 ... 1).map { Double($0) } }

    private func played(_ property: LoomRunProperty, over model: CGFloat, keyframed: Double?, in range: ClosedRange<CGFloat>) -> CGFloat? {
        guard let keyframed = keyframed.map({ CGFloat($0) }) else { return runs?.pose.number(property, over: model, in: range) }
        return runs?.pose.number(property, over: keyframed, in: range, uncovered: true) ?? keyframed
    }

    var isBackfaceHidden: Bool { cullsBackface && !LoomCubeGeometry.isFrontFacing(placedTransform) }
    public var isMoving: Bool { slid != nil || runs?.moves == true || keyframes?.moves == true }
    public var shownOpacity: Double { isConcealed || isBackfaceHidden ? 0 : playedOpacity ?? faded ?? Double(opacity) }
    public var shownCornerRadius: CGFloat { played(.cornerRadius, over: cornerRadius, keyframed: keyframes?.pose.cornerRadius, in: 0 ... .greatestFiniteMagnitude) ?? cornerRadius }
    var shownBorderWidth: CGFloat { runs?.pose.number(.borderWidth, over: borderWidth) ?? borderWidth }
    var shownBorderColor: LoomColor? { runs?.pose.color(.borderColor, over: borderColor) ?? borderColor }
    public var shownBackground: LoomColor? { runs?.pose.color(.backgroundColor, over: backgroundColor) ?? backgroundColor }
    public var shownTurn: Double {
        let turned = placedTransform
        return atan2(Double(turned.b), Double(turned.a)) * 180 / .pi
    }

    var placedTransform: LoomTransform {
        runs?.pose.transform ?? affineTransform
    }

    var hasFlippedSublayers: Bool { holders.reduce(false) { $0 != $1.isGeometryFlipped } }

    private func mirrored(_ own: CGRect) -> CGRect {
        guard let parent = superlayer ?? masked, parent.hasFlippedSublayers else { return own }
        return CGRect(x: own.minX, y: parent.playedFrame.height - own.maxY, width: own.width, height: own.height)
    }

    var runFrame: CGRect {
        let own = mirrored(playedFrame)
        guard let scrolled = (superlayer ?? masked)?.playedScroll else { return own }
        return own.offsetBy(dx: scrolled.x, dy: scrolled.y)
    }

    private var playedBounds: CGRect? { runs?.pose.rect(.bounds, over: CGRect(origin: bounds.origin, size: restingFrame.size)) }

    var playedScroll: CGPoint? {
        guard let played = playedBounds, played.origin != bounds.origin else { return nil }
        return CGPoint(x: bounds.minX - played.minX, y: (bounds.minY - played.minY) * (hasFlippedSublayers ? -1 : 1))
    }

    public var shownContent: CGRect? { playedBounds.map { _ in CGRect(origin: playedScroll ?? .zero, size: bounds.size) } }

    private var restingPosition: CGPoint {
        let size = restingFrame.size
        return CGPoint(x: position.x + anchorPoint.x * (size.width - bounds.width), y: position.y + anchorPoint.y * (size.height - bounds.height))
    }

    private var playedFrame: CGRect {
        guard let pose = runs?.pose else { return restingFrame }
        let at = pose.point(.position, over: restingPosition) ?? restingPosition, size = playedBounds?.size ?? restingFrame.size
        return CGRect(x: at.x - anchorPoint.x * size.width, y: at.y - anchorPoint.y * size.height, width: size.width, height: size.height)
    }

    public var shownScale: CGSize {
        let t = placedTransform, played = keyframes?.pose.scale ?? CGSize(width: 1, height: 1)
        return CGSize(width: hypot(t.a, t.b) * played.width, height: hypot(t.c, t.d) * played.height)
    }

    static func transformed(_ frame: CGRect, anchor: CGPoint, _ t: LoomTransform) -> CGRect {
        if t.isIdentity { return frame }
        let w = frame.width, h = frame.height, dx = (0.5 - anchor.x) * w, dy = (0.5 - anchor.y) * h, width = w * hypot(t.a, t.b), height = h * hypot(t.c, t.d)
        return CGRect(x: frame.minX + anchor.x * w + t.a * dx + t.c * dy + t.tx - width / 2, y: frame.minY + anchor.y * h + t.b * dx + t.d * dy + t.ty - height / 2, width: width, height: height)
    }

    public var shownFrame: CGRect {
        let rest = Self.transformed(runFrame, anchor: anchorPoint, placedTransform), slide = slid ?? .zero, origin = rest.offsetBy(dx: slide.x, dy: slide.y)
        guard let played = keyframes?.pose, played.offset != .zero || played.scale != CGSize(width: 1, height: 1) else { return origin }
        let w = rest.width * played.scale.width, h = rest.height * played.scale.height
        return CGRect(x: origin.minX + origin.width / 2 + played.offset.x - w / 2, y: origin.minY + origin.height / 2 + played.offset.y - h / 2, width: w, height: h)
    }

    public func apply(_ curve: LoomCurve, keyPath: String, from: Any? = nil, to: Any, key: String? = nil, removeOnCompletion: Bool = true, additive: Bool = false, completion: ((Bool) -> Void)? = nil) {
        let name = key ?? keyPath, options: LoomLayerRuns.Options = [additive ? .additive : [], removeOnCompletion ? [] : [.stays, .fillsAfter]]
        if from == nil, let runs, runs.isTracked { runs.settle() }
        let start: LoomAnimatedValue?, end: LoomAnimatedValue
        var content: LoomLayerRuns.Content?, model: LoomAnimatedValue?
        if let path = to as? LoomShapePath {
            content = .paths(from as? LoomShapePath ?? (self as? LoomShapeLayer)?.shownPath ?? path, path)
            (start, end) = (.number(0), .number(1))
        } else if let value = LoomAnimatedValue(to) {
            let shown: LoomAnimatedValue? = keyPath == "opacity" ? .number(CGFloat(shownOpacity)) : keyPath == "cornerRadius" ? .number(shownCornerRadius) : nil
            if from == nil, shown == nil { model = modelValue(of: String(keyPath.prefix { $0 != "." })) }
            (start, end) = (from.flatMap(LoomAnimatedValue.init) ?? shown, value)
        } else {
            completion?(false)
            return
        }
        stopOwnMotion(forKey: name)
        animationPlayer.add(keyPath, from: start, to: end, curve, options, model: model, content: content, forKey: name, completion: completion)
    }

    func modelValue(of property: String) -> LoomAnimatedValue? {
        switch property {
        case "position": return .point(CGPoint(x: restingPosition.x + (slid?.x ?? 0), y: restingPosition.y + (slid?.y ?? 0)))
        case "bounds": return .rect(CGRect(origin: bounds.origin, size: restingFrame.size))
        case "transform": return .transform(LoomTransform3D(affine: affineTransform))
        case "backgroundColor": return .color(backgroundColor ?? .clear)
        case "borderColor": return .color(borderColor ?? .clear)
        case "borderWidth": return .number(borderWidth)
        default: return nil
        }
    }

    public func animateAlpha(from: CGFloat, to: CGFloat, duration: Double, timingFunction: LoomStageCurve = .easeOut, removeOnCompletion: Bool = true, completion: ((Bool) -> Void)? = nil) {
        apply(LoomCurve(kind: timingFunction.kind, duration: duration, delay: 0), keyPath: "opacity", from: from, to: to, removeOnCompletion: removeOnCompletion, completion: completion)
    }

    public func stopLoomMotion() { removeKeyframes() }

    public func animateContents() {
        guard isInHierarchy, picture != nil else { return }
        let now = LoomHostMotion.now()
        animationPlayer.add("arrival", [.number(0), .number(1)], begin: now, duration: LoomLayerTrack.contentsDuration, content: .arrival(now), forKey: "contents")
    }

    public func removeAnimation(forKey key: String) {
        stopOwnMotion(forKey: key)
        runs?.remove(key)
    }

    public func setNeedsDisplay() { changed(302) }

    open func layoutSublayers() {}
    open func hierarchyDidChange() {}

    enum Spot {
        case index(Int), above(SimpleLayer?), below(SimpleLayer?)

        func index(count: Int, find: (SimpleLayer) -> Int?) -> Int {
            switch self {
            case let .index(index): return min(index, count)
            case let .above(sibling): return sibling.flatMap(find).map { $0 + 1 } ?? count
            case let .below(sibling): return sibling.flatMap(find) ?? count
            }
        }
    }

    func stand(_ layer: SimpleLayer, at spot: Spot) {}

    public func addSublayer(_ layer: SimpleLayer) { insert(layer, at: .index(.max)) }
    public func insertSublayer(_ layer: SimpleLayer, at index: UInt32) { insert(layer, at: .index(Int(index))) }

    public func insertSublayer(_ layer: SimpleLayer, above sibling: SimpleLayer?) {
        if layer !== sibling { insert(layer, at: .above(sibling)) }
    }

    public func insertSublayer(_ layer: SimpleLayer, below sibling: SimpleLayer?) {
        if layer !== sibling { insert(layer, at: .below(sibling)) }
    }

    private func insert(_ layer: SimpleLayer, at spot: Spot, replacing old: SimpleLayer? = nil) {
        var allowed: Bool {
            layer !== self && (layer.sublayers?.isEmpty != false || !sequence(first: self, next: \.superlayer).contains { $0 === layer })
        }
        guard allowed else { return }
        if layer.superlayer != nil {
            layer.removeFromSuperlayer()
            guard layer.superlayer == nil, allowed, old == nil || old?.superlayer === self else { return }
        }
        let index = spot.index(count: sublayers?.count ?? 0) { sibling in sublayers?.firstIndex { $0 === sibling } }
        if sublayers == nil { sublayers = [layer] } else { sublayers?.insert(layer, at: index) }
        stand(layer, at: spot)
        layer.superlayer = self
        layer.hierarchyChanged()
        changed(303)
        if let old, old.superlayer === self, layer.superlayer === self { old.removeFromSuperlayer() }
    }

    public func animationKeys() -> [String]? { (runs?.keys).flatMap { $0.isEmpty ? nil : $0 } }

    public func replaceSublayer(_ old: SimpleLayer, with new: SimpleLayer) {
        guard old !== new, old.superlayer === self else { return }
        insert(new, at: .below(old), replacing: old)
    }

    public func removeFromSuperlayer() {
        guard let superlayer else { return }
        superlayer.sublayers?.removeAll { $0 === self }
        self.superlayer = nil
        inlineTexture = nil
        hierarchyChanged()
        superlayer.changed(304)
    }

    public func convert(_ point: CGPoint, to layer: SimpleLayer?) -> CGPoint {
        let shared = turnedOver(point).moved(by: origin)
        return layer.map { $0.convert(shared.moved(by: gap(to: $0)), from: nil) } ?? shared
    }

    public func convert(_ point: CGPoint, from layer: SimpleLayer?) -> CGPoint {
        if let layer { return layer.convert(point, to: self) }
        let start = origin
        return turnedOver(CGPoint(x: point.x - start.x, y: point.y - start.y))
    }

    var origin: CGPoint {
        sequence(first: self, next: \.superlayer).reduce(.zero) { point, layer in
            let placed = layer.mirrored(layer.frame)
            return CGPoint(x: point.x + placed.minX, y: point.y + placed.minY)
        }
    }

    private func turnedOver(_ point: CGPoint) -> CGPoint { hasFlippedSublayers ? CGPoint(x: point.x, y: bounds.height - point.y) : point }

    func resizeSublayers(from previous: CGSize) {
        let change = CGSize(width: bounds.width - previous.width, height: bounds.height - previous.height)
        for layer in sublayers ?? [] where !layer.autoresizingMask.isEmpty {
            layer.frame = layer.frame.resized(by: change, mask: layer.autoresizingMask,
                                              horizontal: (.layerMinXMargin, .layerWidthSizable, .layerMaxXMargin),
                                              vertical: (.layerMinYMargin, .layerHeightSizable, .layerMaxYMargin))
        }
    }

    private static let longestChain = 64
    private var holders: some Sequence<SimpleLayer> { sequence(first: self) { $0.superlayer ?? $0.masked }.prefix(Self.longestChain) }

    var ownWindow: LoomViewWindow? { shownIn?.window }
    var movesIn: LoomHostWindow? { holders.first { $0.ownWindow != nil }?.ownWindow }
    var isAttached: Bool { holders.contains(where: \.isInHierarchy) }

    fileprivate func still(_ depth: Int = 0) -> Bool {
        depth < Self.longestChain && type(of: self) == SimpleLayer.self && mask == nil && runs == nil && keyframes == nil
            && concealed.isEmpty && !isInlinePlane && sublayers?.allSatisfy { $0.still(depth + 1) } != false
    }

    func bump(pixels: Bool = true) {
        for layer in holders {
            if pixels { layer.flat = nil }
            (layer.keeper as? LoomLayerView)?.collected = nil
        }
    }

    func changed(_ reason: UInt32 = 73) { bump(); redraw(reason) }

    func redraw(_ reason: UInt32 = 73) {
        if isInHierarchy { LoomHostMotion.requestFrame(in: movesIn, reason: reason) } else if masked?.keyframes?.isTracked != true { masked?.redraw(reason) }
    }

    private func playRuns(depth: Int = 0) {
        guard depth < Self.longestChain else { return }
        runs.map(LoomHostMotion.play)
        mask?.playRuns(depth: depth + 1)
        for layer in sublayers ?? [] { layer.playRuns(depth: depth + 1) }
    }

    private func hierarchyChanged() {
        let inside = superlayer?.isInHierarchy ?? (shownIn != nil)
        guard inside != isInHierarchy else { return }
        isInHierarchy = inside
        if inside { runs.map(LoomHostMotion.play); mask?.playRuns() }
        hierarchyDidChange()
        if !inside { didExitHierarchy?() }
        for layer in sublayers ?? [] { layer.hierarchyChanged() }
    }
}

public final class LoomLayerView: LoomHostView {
    public let hosted: SimpleLayer
    fileprivate var collected: (clip: CGRect, scale: CGFloat, parts: Any)?
    package func parts<T>(in clip: CGRect, _ collect: (inout [T]) -> Void) -> [T] {
        if let collected, hosted.keeper === self, collected.clip == clip, collected.scale == SimpleLayer.screenScale, let parts = collected.parts as? [T] { return parts }
        var parts: [T] = []
        collect(&parts)
        collected = hosted.keeper === self && hosted.still() ? (clip, SimpleLayer.screenScale, parts) : nil
        return parts
    }
    public internal(set) var contentScale = CGSize(width: 1, height: 1)

    public init(_ layer: SimpleLayer) {
        hosted = layer
        super.init(frame: CGRect(origin: .zero, size: layer.bounds.size))
        (layer.keeper, isEventLess, masksToBounds) = (self, true, false)
    }

    required public convenience init(frame: CGRect) { self.init(SimpleLayer(frame: CGRect(origin: .zero, size: frame.size))) }

    deinit { hosted.shownIn = nil }

    public override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); syncHost() }

    func syncHost() { hosted.shownIn = window != nil || (superview as? LoomView)?.isShown == true ? self : nil }
}

public final class LoomLayerHostRootLayer: SimpleLayer {
    public internal(set) weak var host: LoomLayerHost?

    public override func layoutSublayers() { host?.rootLayerDidLayout() }
    public override func hierarchyDidChange() { host?.view.syncHostedLayers() }
}

public final class LoomLayerHost {
    public let layer = LoomLayerHostRootLayer()
    public let view: LoomView
    public var onEmit: ((String, [Value]) -> Void)?
    public var onUpdate: (() -> Void)?
    public var onIntrinsicSizeChange: ((CGSize) -> Void)?
    public private(set) var intrinsicSize = CGSize.zero
    public let foreground: SimpleLayer = LoomPlaneLayer.make()
    weak var foregroundSlot: LoomLayerHostSlot?
    weak var contentSlot: LoomLayerHostSlot?
    private var arranging = false

    public init(document: Document, context: LoomUIContext, initialState: [String: Value] = [:], size: CGSize = .zero, images: LoomImageSource? = nil,
                layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted, scale: CGFloat? = nil, startsSources: Bool = true, rendersInitially: Bool = true,
                hostTextRegistry: LoomHostText? = nil) {
        view = LoomView(document: document, context: context, initialState: initialState, frame: CGRect(origin: .zero, size: size), images: images, trust: trust,
                        startsSources: false, rendersInitially: false, hostTextRegistry: hostTextRegistry, layoutDirection: .leftToRight)
        view.backgroundToken = "clear"
        view.acceptsFocus = false
        view.passesThroughUnpainted = true
        view.playsHostedLayers = false
        view.hostedLayers = layers
        layer.host = self
        (foreground as? LoomPlaneLayer)?.host = self
        view.documentLayer = layer
        layer.anchorPoint = .zero
        layer.bounds.size = size
        if let scale { layer.contentsScale = scale }
        if startsSources { view.startSources() }
        view.onEmit = { [weak self] name, arguments in self?.onEmit?(name, arguments) }
        view.onUpdate = { [weak self] _ in self?.documentDidUpdate() }
        if rendersInitially { updateNow() }
    }

    public convenience init(document: Document, theme: LoomTheme = .light, initialState: [String: Value] = [:], size: CGSize = .zero, libraries: LoomLibraries = .standard,
                            images: LoomImageSource? = nil, layers: LoomHostedLayerFactory? = nil, trust: LoomTrust = .untrusted, scale: CGFloat? = nil,
                            startsSources: Bool = true, rendersInitially: Bool = true, hostTextRegistry: LoomHostText? = nil) {
        var context = LoomUIContext(theme: theme, localize: { $0 })
        context.libraries = libraries
        self.init(document: document, context: context, initialState: initialState, size: size, images: images, layers: layers, trust: trust, scale: scale,
                  startsSources: startsSources, rendersInitially: rendersInitially, hostTextRegistry: hostTextRegistry)
    }

    public var runtime: LoomRustSession { view.runtime }
    public var layoutEngine: LoomHostLayout { view.layoutEngine }
    public var hasPendingUpdate: Bool { view.hasPendingUpdate }

    public var size: CGSize { get { layer.bounds.size } set { layer.bounds.size = newValue } }

    public var sizesToFit = false { didSet { if sizesToFit != oldValue { refresh() } } }
    public var fittingWidth: CGFloat? { didSet { if fittingWidth != oldValue { refresh() } } }

    public var scale: CGFloat { get { layer.contentsScale } set { if newValue > 0 { layer.contentsScale = newValue } } }

    public var theme: LoomTheme { get { view.theme } set { if newValue.identity != view.theme.identity { view.theme = newValue } } }

    public var backgroundToken: String? { didSet { view.backgroundToken = backgroundToken ?? "clear" } }

    public var images: LoomImageSource? { get { view.images } set { view.images = newValue } }

    public var hostedLayers: LoomHostedLayerFactory? { get { view.hostedLayers } set { view.hostedLayers = newValue } }

    public var playsMedia: Bool { get { view.playsHostedLayers } set { view.playsHostedLayers = newValue } }

    public func updateNow() { view.updateNow() }

    public func fittingSize(for proposal: CGSize = CGSize(width: CGFloat.infinity, height: .infinity)) -> CGSize {
        view.updateIfPending()
        return measure(proposal)
    }

    public func element(id: String) -> Element? { view.element(id: id) }
    public func shownShaderFrames(id: String) -> Int { element(id: id).map(view.surface.shownShaderFrames) ?? 0 }
    public func frame(of element: Element) -> CGRect { view.rect(of: element) }
    public func element(at point: CGPoint, where match: (Element) -> Bool = { _ in true }) -> Element? { view.deepestElement(at: point, where: match) }
    public func takesClick(at point: CGPoint) -> Bool { view.hosted.takesClick(at: point) }

    @discardableResult
    public func click(at point: CGPoint) -> Bool { view.click(at: point) }

    func rootLayerDidLayout() {
        guard !arranging, view.frame.size != layer.bounds.size else { return }
        view.frame.size = layer.bounds.size
    }

    private func refresh() {
        if view.committed { view.updateNow() }
    }

    private func documentDidUpdate() {
        guard !arranging else { return }
        arranging = true
        let measured = measure()
        if sizesToFit { layer.bounds.size = measured }
        view.frame.size = layer.bounds.size
        arranging = false
        let changed = intrinsicSize != measured
        intrinsicSize = measured
        foregroundSlot?.align()
        if changed { onIntrinsicSizeChange?(measured) }
        onUpdate?()
    }
}

public final class LoomPlaneLayer: SimpleLayer {
    public internal(set) weak var host: LoomLayerHost?
    static func make() -> SimpleLayer {
        let layer = LoomPlaneLayer()
        layer.anchorPoint = .zero
        return layer
    }
}

extension LoomCurve {
    static func place(_ layer: SimpleLayer, in frame: CGRect, curve: LoomCurve?) { layer.frame = frame }
}

open class LoomLayerSlot {
    private final class Place {
        var resized: ((CGSize) -> Void)?, moved: ((Bool) -> Void)?
        var size = CGSize.zero
        weak var window: LoomViewWindow?
        let observations = LoomHostObservations()
    }

    public let view: LoomHostView
    private let place = Place()
    public var onResize: ((CGSize) -> Void)? { get { place.resized } set { place.resized = newValue } }
    public var onMove: ((Bool) -> Void)? { get { place.moved } set { place.moved = newValue } }

    public init(content: LoomHostView? = nil, flipped: Bool = true, interactive: Bool = false) {
        view = content ?? LoomHostView(frame: .zero)
        view.isEventLess = !interactive
        view.layerSlotPlace = place
        place.size = view.frame.size
        place.observations.watch(LoomHostView.frameDidChangeNotification, of: view) { [weak place, weak view] in
            guard let place, let size = view?.frame.size, place.size != size else { return }
            place.size = size
            place.resized?(size)
        }
        place.observations.watch(LoomHostView.didMoveToWindowNotification, of: view) { [weak place, weak view] in
            guard let place, let view else { return }
            let changed = place.window !== view.window
            place.window = view.window
            place.moved?(changed)
        }
    }
}
#endif

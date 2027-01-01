import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

final class LoomActionlessDelegate: NSObject, CALayerDelegate {
    static let shared = LoomActionlessDelegate()

    func action(for layer: CALayer, forKey event: String) -> CAAction? {
        NSNull()
    }
}

func loomSnapPixels(_ r: CGRect, scale s: CGFloat) -> CGRect {
    guard LoomRuntimeLimits.isSane(r) else { return .zero }
    let x0 = (r.minX * s).rounded() / s, y0 = (r.minY * s).rounded() / s
    let x1 = (r.maxX * s).rounded() / s, y1 = (r.maxY * s).rounded() / s
    return CGRect(x: x0, y: y0, width: max(0, x1 - x0), height: max(0, y1 - y0))
}

extension CALayer {
    func retireFromSuperlayer() {
        LoomFrameCommit.retire(self)
        removeFromSuperlayer()
    }

    func prepareLoomContent() {
        anchorPoint = .zero
        actions = ["bounds": NSNull(), "position": NSNull(), "sublayers": NSNull()]
    }

    var shownContents: AnyObject? { contents as AnyObject? }
}

class LoomMotionLayer: CALayer {
    final private(set) var appliedGravity: CALayerContentsGravity?
    final private(set) var modelAnchorPoint = CGPoint(x: 0.5, y: 0.5)
    final private(set) var modelShadowOpacity: Float = 0
    final private(set) var modelMasksToBounds = false
    final private(set) var modelHasSublayerTransform = false
    final private(set) var modelHasTransform = false

    override var transform: CATransform3D {
        get { super.transform }
        set {
            super.transform = newValue
            modelHasTransform = !CATransform3DIsIdentity(newValue)
        }
    }

    override func setAffineTransform(_ m: CGAffineTransform) {
        super.setAffineTransform(m)
        modelHasTransform = !m.isIdentity
    }

    override func add(_ anim: CAAnimation, forKey key: String?) {
        super.add(anim, forKey: key)
        added(anim, forKey: key)
    }

    func added(_ anim: CAAnimation, forKey key: String?) {}

    override var contentsGravity: CALayerContentsGravity {
        get { super.contentsGravity }
        set {
            super.contentsGravity = newValue
            appliedGravity = newValue
        }
    }

    override var anchorPoint: CGPoint {
        get { super.anchorPoint }
        set {
            super.anchorPoint = newValue
            modelAnchorPoint = newValue
        }
    }

    override var shadowOpacity: Float {
        get { super.shadowOpacity }
        set {
            super.shadowOpacity = newValue
            modelShadowOpacity = newValue
        }
    }

    override var masksToBounds: Bool {
        get { super.masksToBounds }
        set {
            super.masksToBounds = newValue
            modelMasksToBounds = newValue
        }
    }

    override var sublayerTransform: CATransform3D {
        get { super.sublayerTransform }
        set {
            super.sublayerTransform = newValue
            modelHasSublayerTransform = !CATransform3DIsIdentity(newValue)
        }
    }
}

extension CALayer: LoomPausableLayer {
    var holdsAnimations: Bool { speed == 0 }
    var animationNames: [String] { animationKeys() ?? [] }

    func pausableAnimation(named name: String) -> LoomPausableAnimation? {
        animation(forKey: name).map {
            LoomPausableAnimation(repeatCount: $0.repeatCount, repeatDuration: $0.repeatDuration, isRemovedOnCompletion: $0.isRemovedOnCompletion)
        }
    }

    func removeAnimation(named name: String) { removeAnimation(forKey: name) }

    func forEachPausableChild(_ body: (LoomPausableLayer) -> Void) {
        sublayers?.forEach(body)
        if let mask { body(mask) }
    }
}

extension LoomLayer: LoomPauseMarkedLayer {}

class LoomLayer: LoomMotionLayer {
    private final var ownerLink: ElementLink?
    final var owner: Element? {
        get { ownerLink?.element }
        set { ownerLink = newValue?.link }
    }
    final var surface: LoomSurface?
    final var inactivePauseMark: UInt32 = 0
    var rasterSpace = LoomRasterSpace.sRGB
    var hosted: LoomHostedLayer?
    var hostedKey: String?
    var hostedPlaying = false
    var hostedShown = false
    var hostedSize: CGSize?
    var hostedVisibleSince: CFTimeInterval = 0
    weak var hostedPlaybackAncestor: Element?
    var hostedRect = CGRect.null
    var hostedGeneration = -1
    weak var hostedScrollContent: CALayer?
    var hostedScrollID: ObjectIdentifier?
    var playingHostIndex: Int?
    static var geometryGeneration = 0

    var mayMove = false
    var pressTransform: CATransform3D?
    private(set) var modelCornerRadius: CGFloat = 0
    private(set) var modelCornerContinuous = false
    private(set) var modelMaskedCorners: CACornerMask = LoomCornerRadii.all

    func setCornerCurve(continuous: Bool) {
        guard continuous != modelCornerContinuous else { return }
        modelCornerContinuous = continuous
        loomContinuousCorners = continuous
    }

    func setMaskedCorners(_ mask: CACornerMask) {
        guard mask != modelMaskedCorners else { return }
        modelMaskedCorners = mask
        maskedCorners = mask
    }

    final func renderWithoutMask(in context: CGContext) {
        let mask = super.mask
        super.mask = nil
        render(in: context)
        super.mask = mask
    }

    override var cornerRadius: CGFloat {
        get { super.cornerRadius }
        set {
            super.cornerRadius = newValue
            modelCornerRadius = newValue
        }
    }

    override init() {
        super.init()
        commonInit()
    }

    override init(layer: Any) {
        super.init(layer: layer)
    }

    required init?(coder: NSCoder) { fatalError() }

    func commonInit() {
        if anchorPoint != CGPoint(x: 0.5, y: 0.5) { anchorPoint = CGPoint(x: 0.5, y: 0.5) }
    }

    override func action(forKey event: String) -> CAAction? {
        NSNull()
    }

    var shader: LoomShaderState?

    func configure(_ e: Element, theme: LoomTheme) {}
}

extension LoomPageLayers {
    var limits: LoomLimits { LoomLimits.of(trust) }

    func applyBackdropSurface(_ l: LoomLayer, _ s: LoomBackdropStyle) {
        applyGlass(l, s)
        applyMaterial(l, s)
        applyVariableBlur(l, s.backdrop)
        applyDisplacement(l, s.backdrop)
    }

    func applyEmitter(_ l: LoomLayer, _ e: Element, _ made: LoomHostedEmitter?) {
        guard let made else {
            l.surface?.emitter?.retireFromSuperlayer()
            l.surface?.emitter = nil
            return
        }
        let surface = l.surfaceIfNeeded()
        let emitter = surface.emitter ?? LoomEmitterLayer()
        if surface.emitter == nil {
            l.addSublayer(emitter)
            surface.emitter = emitter
            if particleEmitters == nil { particleEmitters = .weakObjects() }
            particleEmitters?.add(emitter)
            if dustFrozen { SpoilerDust.freeze(emitter, true) }
        }
        let size = l.bounds.size, v = e.style.particles
        emitter.frame = l.bounds
        emitter.emitterPosition = CGPoint(x: size.width * made.area.minX, y: size.height * made.area.minY)
        emitter.emitterSize = CGSize(width: size.width * made.area.width, height: size.height * made.area.height)
        emitter.emitterShape = CAEmitterLayerEmitterShape(rawValue: LoomSurfaceValues.field(v, "shape")?.text ?? "point")
        emitter.emitterMode = CAEmitterLayerEmitterMode(rawValue: LoomSurfaceValues.field(v, "mode")?.text ?? "volume")
        emitter.renderMode = CAEmitterLayerRenderMode(rawValue: LoomSurfaceValues.field(v, "renderMode")?.text ?? "unordered")
        guard emitter.emission != made.emission else {
            guard emitter.playing != made.playing else { return }
            emitter.playing = made.playing
            return burst(emitter)
        }
        (emitter.emission, emitter.spill, emitter.playing, emitter.isHidden) = (made.emission, 0, made.playing, made.hidden)
        let isKeyed = LoomParticleColors.apply(made.emission.keys, to: emitter)
        emitter.emitterCells = made.emission.cells.map { $0.emitterCell(emitter, isKeyed: isKeyed, theme: theme, contentsScale: scale) }
        emitter.beginTime = CACurrentMediaTime()
        burst(emitter)
    }

    static var burstKey: String { "loom.burst" }

    private func burst(_ emitter: LoomEmitterLayer) {
        let seconds = emitter.emission?.burst
        emitter.removeAnimation(forKey: Self.burstKey)
        emitter.birthRate = emitter.playing && seconds == nil ? 1 : 0
        guard emitter.playing, let seconds else { return }
        if effectBudget != nil, !emitterGate.take((hostView as? any LoomPageView)?.runtime.userActions ?? 0) { return }
        let a = CABasicAnimation("birthRate", from: 1, to: 1, seconds: seconds)
        emitter.add(a, forKey: Self.burstKey)
    }

}

final class LoomEmitterLayer: CAEmitterLayer {
    var emission: LoomHostedEmitter.Emission?
    var playing = true, spill: CGFloat = 0
    override func action(forKey event: String) -> CAAction? { NSNull() }
}

struct LoomHostedEmitter {
    struct Emission: Equatable {
        let burst: Double?
        let keys: [[Double]]
        let cells: [Cell]
    }

    struct Cell: Equatable {
        let image: String
        let numbers: [Double]
    }

    let area: CGRect
    let playing, hidden: Bool
    let emission: Emission

    static func read(_ bytes: LoomRustReader?) -> (isSprite: Bool, emitter: LoomHostedEmitter?)? {
        guard var reader = bytes, let sprite = reader.byte() else { return nil }
        return (sprite != 0, LoomHostedEmitter(&reader))
    }

    private init?(_ reader: inout LoomRustReader) {
        guard let area = reader.rect(), let playing = reader.byte(), let hidden = reader.byte(), let burst = reader.double(),
              let keys = reader.items(minimum: 40, { r in (0..<5).compactMap { _ in r.double() } }),
              let cells = reader.items(minimum: 208, { r -> Cell? in
                  guard let image = r.text(), let numbers = r.items(minimum: 8, { $0.double() }), numbers.count == 25 else { return nil }
                  return Cell(image: image, numbers: numbers)
              }) else { return nil }
        (self.area, self.playing, self.hidden) = (area, playing != 0, hidden != 0)
        emission = Emission(burst: burst > 0 ? burst : nil, keys: keys, cells: cells)
    }
}

extension LoomHostedEmitter.Cell {
    func emitterCell(_ emitter: LoomEmitterLayer, isKeyed: Bool, theme: LoomTheme, contentsScale: CGFloat) -> CAEmitterCell {
        let c = CAEmitterCell(), n = numbers, color = isKeyed ? [1, 1, 1, 1] : Array(n[15..<19])
        (c.birthRate, c.lifetime, c.lifetimeRange) = (Float(n[0]), Float(n[1]), Float(n[2]))
        (c.velocity, c.velocityRange, c.emissionLongitude, c.emissionRange) = (n[3], n[4], n[5], n[6])
        (c.spin, c.spinRange, c.scale, c.scaleRange, c.scaleSpeed) = (n[7], n[8], n[9], n[10], n[11])
        (c.xAcceleration, c.yAcceleration) = (n[12], n[13])
        c.color = CGColor(colorSpace: LoomRasterSpace.sRGB, components: color.map { CGFloat($0) })
        (c.redRange, c.greenRange, c.blueRange, c.alphaRange) = (Float(n[19]), Float(n[19]), Float(n[19]), Float(n[20]))
        if !isKeyed { (c.redSpeed, c.greenSpeed, c.blueSpeed, c.alphaSpeed) = (Float(n[21]), Float(n[22]), Float(n[23]), Float(n[24])) }
        let size = CGFloat(n[14]), name = image
        let bitmap = name.isEmpty ? Self.dot(size: size, scale: contentsScale) : (theme.images?(name) ?? ImageLayer.render(name, size: CGSize(width: size, height: size), color: LoomTheme.rgb(0xFFFFFF), scale: contentsScale, weight: nil))
        (c.contents, c.contentsScale) = (bitmap, contentsScale)
        let life = CGFloat(c.lifetime + c.lifetimeRange), travel = life * (abs(c.velocity) + abs(c.velocityRange) + life * hypot(c.xAcceleration, c.yAcceleration) / 2)
        let radius = hypot(CGFloat(bitmap?.width ?? 0), CGFloat(bitmap?.height ?? 0)) / (2 * contentsScale)
        emitter.spill = max(emitter.spill, travel + radius * (abs(c.scale) + abs(c.scaleRange) + max(0, c.scaleSpeed) * life))
        return c
    }

    static func dot(size: CGFloat, scale: CGFloat) -> CGImage? {
        let side = size * scale
        guard side.isFinite, let pixels = LoomRuntimeLimits.bitmap(width: max(1, side), height: max(1, side), scale: 1, rounding: .down)?.width else { return nil }
        var picture = LoomPictureDrawing(size: CGSize(width: pixels, height: pixels), space: LoomRasterSpace.sRGB)
        picture.fillEllipse(picture.bounds, LoomTheme.rgb(0xFFFFFF))
        return picture.image()
    }
}

enum LoomParticleColors {
    static let behaviorsKey = "emitterBehaviors"
    static let channels = ["color.red", "color.green", "color.blue", "color.alpha"]

    static func behavior() -> NSObject? { SpoilerDust.behavior("valueOverLife") }

    static func apply(_ keys: [[Double]], to emitter: CAEmitterLayer) -> Bool {
        guard !keys.isEmpty else {
            if emitter.value(forKey: behaviorsKey) != nil { emitter.setValue(nil, forKey: behaviorsKey) }
            return false
        }
        let locations = keys.map { $0[0] }
        var behaviors: [NSObject] = []
        for (index, channel) in channels.enumerated() {
            guard let b = behavior() else { emitter.setValue(nil, forKey: behaviorsKey); return false }
            b.setValue(channel, forKey: "keyPath")
            b.setValue(keys.map { $0[index + 1] }, forKey: "values")
            b.setValue(locations, forKey: "locations")
            behaviors.append(b)
        }
        emitter.setValue(behaviors, forKey: behaviorsKey)
        return true
    }
}

final class FieldLayer: LoomLayer, LoomInkedField {
    var editor: Value?
    var inputFrame: CGRect?
    var mediaLevel: Float?
    struct Key: Equatable {
        let text: String
        let placeholder: String
        let secure: Bool
        let foreground: CGColor?
        let size: CGSize
        let scale: CGFloat
    }

    weak var inkPlace: CALayer? { didSet { gatherInk() } }
    var inkLayers: [CALayer] { preview.map { [$0] } ?? [] }
    private(set) var preview: LoomLayer?
    var previewKey: Key?

    func show(_ p: LoomNativePreview, key: Key) {
        previewKey = key
        let l: LoomLayer
        if let existing = preview {
            l = existing
        } else {
            l = LoomLayer()
            l.anchorPoint = .zero
            ink.addSublayer(l)
            preview = l
        }
        l.contentsScale = key.scale
        l.frame = p.frame
        l.contents = p.image
        l.isHidden = p.image == nil
    }

    func clearPreview() {
        previewKey = nil
        preview?.removeFromSuperlayer()
        preview = nil
    }

    var previewFrame: CGRect? {
        guard let p = preview, previewKey != nil else { return nil }
        return p.frame
    }
}

final class StreamedText {
    struct Band {
        let top: Int
        let image: CGImage
    }

    private struct Canvas {
        let plan: TextRasterizer.Plan
        let width: Int
        let height: Int
        let left: CGFloat
        let origin: CGPoint
        let outset: CGSize

        init?(_ box: TextBox, _ plan: TextRasterizer.Plan) {
            let new = plan.key
            outset = box.outset
            guard let (fullWidth, height) = TextRasterizer.bitmapSize(new.size, scale: new.scale, outset: outset) else { return nil }
            self.plan = plan
            self.height = height
            left = new.mode == 0 ? outset.width : 0
            width = fullWidth - Int((outset.width - left) * 2 * new.scale)
            origin = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: new.size), inset: new.inset, align: new.align)
        }

        func textY(_ row: Int) -> CGFloat {
            CGFloat(row) / plan.key.scale - outset.height - origin.y
        }

        func drawText(_ box: TextBox, in ctx: CGContext, bottom: Int, lines: ClosedRange<CGFloat>?) {
            let key = plan.key
            ctx.translateBy(x: 0, y: CGFloat(bottom))
            ctx.scaleBy(x: key.scale, y: -key.scale)
            ctx.translateBy(x: left, y: outset.height)
            TextLayer.drawText(box, in: ctx, bounds: CGRect(origin: .zero, size: key.size), color: key.color, inset: key.inset, align: key.align,
                               backingScale: key.scale, within: lines)
        }
    }

    static let bandHeight = 512
    private let lock = NSLock()
    private weak var image: CGImage?
    private var bands: [Band] = []
    private var pixels = (width: 0, height: 0)
    private var key: TextRasterizer.Key?
    private weak var box: TextBox?

    static func fillsBands(_ box: TextBox, _ plan: TextRasterizer.Plan) -> Bool {
        plan.size.height * plan.key.scale > CGFloat(4 * bandHeight) && box.drawsInBands
    }

    func draw(_ next: TextBox, _ plan: TextRasterizer.Plan) -> CGImage? {
        guard let canvas = Canvas(next, plan), LoomBitmap.rowBytes(canvas.width) * canvas.height >= LoomBitmap.ownedLimit else { return nil }
        lock.lock()
        defer { lock.unlock() }
        let kept = image == nil ? nil : keptRows(next, canvas)
        let source = image
        let drawn = LoomBitmap.draw(width: canvas.width, height: canvas.height, space: plan.key.space) { ctx in
            if let kept, let source {
                Self.copy(source, rows: kept.rows, in: ctx, width: canvas.width, height: canvas.height)
            }
            canvas.drawText(next, in: ctx, bottom: canvas.height, lines: kept.map { $0.top ... .infinity })
        }
        remember(next, canvas)
        (bands, image) = ([], drawn)
        return drawn
    }

    func drawBands(_ next: TextBox, _ plan: TextRasterizer.Plan) -> [Band]? {
        guard let canvas = Canvas(next, plan) else { return nil }
        lock.lock()
        defer { lock.unlock() }
        let kept = bands.isEmpty ? nil : keptRows(next, canvas)
        let keptRows = kept?.rows ?? 0
        var drawn: [Band] = []
        for (index, top) in stride(from: 0, to: canvas.height, by: Self.bandHeight).enumerated() {
            let height = min(Self.bandHeight, canvas.height - top)
            let old = index < bands.count ? bands[index] : nil
            if let old, old.image.width == canvas.width, old.image.height == height, top + height <= keptRows {
                drawn.append(old)
                continue
            }
            let rows = max(0, min(keptRows - top, height))
            let first = max(kept?.top ?? -.infinity, canvas.textY(top) - 1)
            let image = LoomBitmap.draw(width: canvas.width, height: height, space: plan.key.space) { ctx in
                if rows > 0, let old {
                    Self.copy(old.image, rows: rows, in: ctx, width: canvas.width, height: height)
                }
                canvas.drawText(next, in: ctx, bottom: height + top, lines: first ... max(first, canvas.textY(top + height) + 1))
            }
            guard let image else {
                forgetDrawing()
                return nil
            }
            drawn.append(Band(top: top, image: image))
        }
        remember(next, canvas)
        (bands, image) = (drawn, nil)
        return drawn
    }

    static func origin(_ box: TextBox, _ plan: TextRasterizer.Plan, in size: CGSize) -> CGPoint? {
        guard let (_, height) = TextRasterizer.bitmapSize(plan.size, scale: plan.key.scale, outset: box.outset) else { return nil }
        let scale = plan.key.scale
        let width = ((plan.size.width + (plan.mode == 0 ? TextLayer.outset.width * 2 : 0)) * scale).rounded(.up)
        let spareX = size.width * scale - width
        let x = plan.mode == 1 ? 0 : plan.mode == 2 ? spareX : spareX / 2
        let y = (size.height * scale - CGFloat(height)) / 2
        return x == x.rounded() && y == y.rounded() ? CGPoint(x: x / scale, y: y / scale) : nil
    }

    static func show(_ drawn: [Band], on host: CALayer, layers: inout [CALayer], at origin: CGPoint, scale: CGFloat) {
        LoomLayerTransaction.begin(animated: false)
        if host.contents != nil { host.contents = nil }
        while layers.count > drawn.count { layers.removeLast().removeFromSuperlayer() }
        for (index, band) in drawn.enumerated() {
            let layer: CALayer
            if index < layers.count {
                layer = layers[index]
            } else {
                layer = CALayer()
                layer.anchorPoint = .zero
                layer.edgeAntialiasingMask = []
                layers.append(layer)
            }
            if layer.superlayer !== host { host.insertSublayer(layer, at: 0) }
            let frame = CGRect(x: origin.x, y: origin.y + CGFloat(band.top) / scale, width: CGFloat(band.image.width) / scale, height: CGFloat(band.image.height) / scale)
            if layer.contentsScale != scale { layer.contentsScale = scale }
            if layer.frame != frame { layer.frame = frame }
            if layer.contents as AnyObject? !== band.image { layer.contents = band.image }
        }
        LoomLayerTransaction.commit()
    }

    static func join(_ images: [CGImage], space: CGColorSpace) -> CGImage? {
        guard let width = images.first?.width else { return nil }
        let height = images.reduce(0) { $0 + $1.height }
        return LoomBitmap.draw(width: width, height: height, space: space) { ctx in
            ctx.setBlendMode(.copy)
            ctx.interpolationQuality = .none
            var bottom = height
            for image in images {
                bottom -= image.height
                ctx.draw(image, in: CGRect(x: 0, y: bottom, width: width, height: image.height))
            }
        }
    }

    func forget() {
        lock.lock()
        defer { lock.unlock() }
        forgetDrawing()
    }

    private func forgetDrawing() {
        (bands, image, key, box) = ([], nil, nil, nil)
    }

    private func remember(_ next: TextBox, _ canvas: Canvas) {
        (key, box, pixels) = (canvas.plan.key, next, (canvas.width, canvas.height))
    }

    private static func copy(_ image: CGImage, rows: Int, in ctx: CGContext, width: Int, height: Int) {
        let copyWidth = min(image.width, width)
        ctx.saveGState()
        ctx.clip(to: CGRect(x: 0, y: height - rows, width: copyWidth, height: rows))
        ctx.setBlendMode(.copy)
        ctx.interpolationQuality = .none
        ctx.draw(image, in: CGRect(x: 0, y: height - image.height, width: image.width, height: image.height))
        ctx.restoreGState()
        ctx.clip(to: CGRect(x: 0, y: 0, width: width, height: height - rows))
    }

    private func keptRows(_ next: TextBox, _ canvas: Canvas) -> (top: CGFloat, rows: Int)? {
        let new = canvas.plan.key
        guard let old = key, let box, box.outset == canvas.outset,
              pixels.width == canvas.width || (pixels.width < canvas.width && new.mode == 0 && old.align == .start && new.align == .start && !box.key.naturalAlignment && !next.key.naturalAlignment),
              old.ink == box.inkVersion, old.mode == new.mode,
              (pixels.width == canvas.width && pixels.height == canvas.height) || !box.backgrounds.contains(where: { $0.shape == .pill || $0.shape == .block }) && !next.backgrounds.contains(where: { $0.shape == .pill || $0.shape == .block }),
              old.scale == new.scale, old.color == new.color, old.space == new.space, old.inset == new.inset,
              canvas.origin == TextLayer.origin(box, bounds: CGRect(origin: .zero, size: old.size), inset: old.inset, align: old.align),
              let top = next.unchangedHeight(since: box) else { return nil }
        let rows = Int(((top + canvas.origin.y + canvas.outset.height) * new.scale).rounded(.up))
        return rows > 0 && rows <= min(canvas.height, pixels.height) ? (top, rows) : nil
    }
}

final class TextRasterizer {
    static let shared = TextRasterizer()
    let queue = DispatchQueue(label: "loom.text", qos: .userInitiated, attributes: .concurrent)
    private let tileQueue = DispatchQueue(label: "loom.text.tiles", qos: .userInitiated)
    struct Key: Hashable {
        var box: UInt64
        let ink: Int
        let color: CGColor
        let size: CGSize
        let scale: CGFloat
        let inset: Insets
        let align: Align
        let space: CGColorSpace
        let mode: UInt8

        func hash(into h: inout Hasher) {
            h.combine(box)
            h.combine(size.width)
            h.combine(size.height)
            h.combine(mode)
        }

        static func == (l: Key, r: Key) -> Bool {
            l.box == r.box && l.ink == r.ink && l.size == r.size && l.scale == r.scale && l.inset == r.inset && l.align == r.align && l.mode == r.mode
                && (l.color === r.color || l.color == r.color) && (l.space === r.space || l.space == r.space)
        }
    }

    struct Plan {
        let key: Key
        let size: CGSize
        let inset: Insets
        let align: Align
        let mode: UInt8

        static func gravity(_ mode: UInt8) -> CALayerContentsGravity {
            mode == 1 ? .left : (mode == 2 ? .right : .center)
        }
    }

    private let cache = LoomImageCache<Key>(byteLimit: 32 << 20, countLimit: 4000)
    var cacheBytes: Int { cache.bytes }
    var asyncEnabled = false
    private(set) var rendered = 0

    static func key(_ box: TextBox, _ color: CGColor, _ size: CGSize, _ scale: CGFloat, _ inset: Insets, _ align: Align, _ space: CGColorSpace, mode: UInt8 = 0) -> Key {
        Key(box: box.serial, ink: box.inkVersion, color: color, size: size, scale: scale, inset: inset, align: align, space: space, mode: mode)
    }

    static func plan(_ box: TextBox, color: CGColor, size: CGSize, scale: CGFloat, inset: Insets, align: Align, space: CGColorSpace, fitWrapped: Bool = false, ink: (() -> CGRect?)? = nil) -> Plan {
        let o = TextLayer.outset
        if box.key.host == nil, align == .start || align == .end {
            let sideInset = align == .start ? inset.leading : inset.trailing
            if fitWrapped || size.width >= ceil(sideInset + box.size.width + o.width) + 1, size.width - inset.horizontal >= box.size.width - 0.5 {
                let resolved = ink.map { $0() } ?? box.planInk()
                let edgePad = (box.smoothFonts(at: scale) ? 0.4 : 0) / max(1, scale)
                if align == .start {
                    let leftSafe = resolved.map { inset.leading + $0.minX >= edgePad } ?? (inset.leading >= o.width)
                    if leftSafe {
                        let rightExtent = resolved.map { max(box.size.width, $0.maxX) } ?? box.size.width
                        let fits = fitWrapped && resolved.map { $0.maxX + edgePad <= box.size.width } == true
                        let cw = ceil(inset.leading + rightExtent + (fits ? 0 : o.width))
                        if cw + (fits ? 0 : 1) <= size.width {
                            let compactSize = CGSize(width: cw, height: size.height)
                            let compactInset = Insets(top: inset.top, leading: inset.leading, bottom: inset.bottom, trailing: 0)
                            let k = key(box, color, compactSize, scale, compactInset, .start, space, mode: 1)
                            return Plan(key: k, size: compactSize, inset: compactInset, align: .start, mode: 1)
                        }
                    }
                } else {
                    let rightSafe = resolved.map { inset.trailing + (box.size.width - $0.maxX) >= edgePad } ?? (inset.trailing >= o.width)
                    if rightSafe {
                        let leftOverhang = resolved.map { max(0, -$0.minX) } ?? 0
                        let cw = ceil(inset.trailing + box.size.width + leftOverhang + o.width)
                        if cw + 1 <= size.width {
                            let compactSize = CGSize(width: cw, height: size.height)
                            let compactInset = Insets(top: inset.top, leading: 0, bottom: inset.bottom, trailing: inset.trailing)
                            let k = key(box, color, compactSize, scale, compactInset, .end, space, mode: 2)
                            return Plan(key: k, size: compactSize, inset: compactInset, align: .end, mode: 2)
                        }
                    }
                }
            }
        }
        let k = key(box, color, size, scale, inset, align, space, mode: 0)
        return Plan(key: k, size: size, inset: inset, align: align, mode: 0)
    }

    func store(_ key: Key, _ image: CGImage, box: TextBox) {
        guard !box.key.secret else { return }
        box.rasterized = true
        if let host = box.key.host as? RegisteredHostTextIdentity {
            if image.bytesPerRow * image.height <= 256 * 1024 {
                host.raster = (key, image)
            }
            return
        }
        cache.set(key, image, owner: box.rasterOwner)
    }

    private func keep(_ drawing: Drawing?, _ key: Key, box: TextBox) {
        switch drawing {
        case .image(let image): store(key, image, box: box)
        case .bands(let bands): cache.reserve(key, bytes: bands.reduce(0) { $0 + $1.image.bytesPerRow * $1.image.height }, owner: box.rasterOwner)
        case nil: break
        }
    }

    func purge() { cache.removeAll() }

    func discard(_ key: Key) { cache.remove { $0 == key } }

    func removeOrphans() { cache.removeOrphans() }

    func waitForPending() {
        queue.sync(flags: .barrier) {}
    }

    static func bitmapSize(_ size: CGSize, scale: CGFloat, outset o: CGSize) -> (Int, Int)? {
        guard size.width > 0, size.height > 0, let (bw, bh) = LoomRuntimeLimits.bitmap(width: size.width, height: size.height, scale: scale) else { return nil }
        let pw = bw + Int(o.width * 2 * scale), ph = bh + Int(o.height * 2 * scale)
        guard pw <= LoomRuntimeLimits.bitmapSide, ph <= LoomRuntimeLimits.bitmapSide, pw * ph <= LoomRuntimeLimits.bitmapPixels else { return nil }
        return (pw, ph)
    }

    static func draw(_ box: TextBox, color: CGColor, size: CGSize, scale: CGFloat, inset: Insets, align: Align, space: CGColorSpace, selection: (range: NSRange, color: CGColor)? = nil, spoiler: TextBox.SpoilerMode = .hidden) -> CGImage? {
        let o = box.outset
        guard let (pw, ph) = bitmapSize(size, scale: scale, outset: o) else { return nil }
        return LoomBitmap.draw(width: pw, height: ph, space: space, shareStride: true) { ctx in
            ctx.translateBy(x: 0, y: CGFloat(ph))
            ctx.scaleBy(x: scale, y: -scale)
            ctx.translateBy(x: o.width, y: o.height)
            TextLayer.drawText(box, in: ctx, bounds: CGRect(origin: .zero, size: size), color: color, inset: inset, align: align, backingScale: scale, selection: selection, spoiler: spoiler)
        }
    }

    static func tallBitmap(size: CGSize, scale: CGFloat, outset: CGSize) -> (width: Int, height: Int)? {
        let height = (size.height * scale).rounded(.up) + (outset.height * 2 * scale).rounded(.down)
        guard height > CGFloat(LoomRuntimeLimits.bitmapSide) else { return nil }
        let width = (size.width * scale).rounded(.up) + (outset.width * 2 * scale).rounded(.down)
        guard (1...CGFloat(LoomRuntimeLimits.bitmapSide)).contains(width),
              height <= CGFloat(LoomRuntimeLimits.bitmapPixels / Int(width)) else { return nil }
        return (Int(width), Int(height))
    }

    static let tileHeight = LoomRuntimeLimits.bitmapSide / 2

    func drawTiles(_ box: TextBox, key: Key, pixels: (width: Int, height: Int),
                   selection: (range: NSRange, color: CGColor)?, spoiler: TextBox.SpoilerMode,
                   complete: @escaping ([(frame: CGRect, image: CGImage)]) -> Void) -> DispatchWorkItem {
        let work = DispatchWorkItem {
            let outset = box.outset
            var tiles: [(frame: CGRect, image: CGImage)] = []
            for top in stride(from: 0, to: pixels.height, by: Self.tileHeight) {
                let height = min(Self.tileHeight, pixels.height - top)
                guard let bitmap = LoomBitmap(width: pixels.width, height: height, space: key.space) else { break }
                let ctx = bitmap.context
                ctx.translateBy(x: 0, y: CGFloat(height + top))
                ctx.scaleBy(x: key.scale, y: -key.scale)
                ctx.translateBy(x: outset.width, y: outset.height)
                TextLayer.drawText(box, in: ctx, bounds: CGRect(origin: .zero, size: key.size), color: key.color,
                                   inset: key.inset, align: key.align, backingScale: key.scale, selection: selection, spoiler: spoiler)
                guard let image = bitmap.makeImage() else { break }
                tiles.append((CGRect(x: -outset.width, y: CGFloat(top) / key.scale - outset.height,
                                     width: CGFloat(pixels.width) / key.scale, height: CGFloat(height) / key.scale), image))
            }
            let result = tiles.reduce(0) { $0 + $1.image.height } == pixels.height ? tiles : []
            DispatchQueue.main.async {
                LoomFrameCommit.deliver(refreshingShaders: true) { complete(result) }
            }
        }
        tileQueue.async(execute: work)
        return work
    }

    static func crop(_ box: TextBox, size: CGSize, scale: CGFloat, inset: Insets, align: Align, pw: Int, ph: Int, direct: Bool = false) -> (x: Int, y: Int)? {
        guard LoomBitmap.rowBytes(pw) * ph < LoomBitmap.ownedLimit else { return nil }
        if direct, box.outset == TextLayer.outset, size.width - box.size.width <= 12, size.height - box.size.height <= 12 { return (0, 0) }
        guard let ink = box.ink(), !ink.isEmpty else { return nil }
        let o = box.outset, at = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: size), inset: inset, align: align)
        let pad = box.smoothFonts(at: scale) ? TextBox.inkPad + 1 : TextBox.inkPad
        return InkPixelBox(x: InkPixelSpan(from: (ink.minX + at.x + o.width) * scale, to: (ink.maxX + at.x + o.width) * scale, pad: pad),
                           y: InkPixelSpan(from: (ink.minY + at.y + o.height) * scale, to: (ink.maxY + at.y + o.height) * scale, pad: pad))
            .margins(width: pw, height: ph)
    }

    static func raster(_ box: TextBox, color: CGColor, size: CGSize, scale: CGFloat, inset: Insets, align: Align, space: CGColorSpace, direct: Bool = false) -> CGImage? {
        let o = box.outset
        guard size.width > 0, size.height > 0, let (bw, bh) = LoomRuntimeLimits.bitmap(width: size.width, height: size.height, scale: scale) else { return nil }
        let pw = bw + Int(o.width * 2 * scale), ph = bh + Int(o.height * 2 * scale)
        guard pw <= LoomRuntimeLimits.bitmapSide, ph <= LoomRuntimeLimits.bitmapSide, pw * ph <= LoomRuntimeLimits.bitmapPixels else { return nil }
        if size == PickerEmojiRaster.size, let image = PickerEmojiRaster.raster(box, color: color, scale: scale, inset: inset, width: pw, height: ph, space: space) {
            return image
        }
        guard let c = crop(box, size: size, scale: scale, inset: inset, align: align, pw: pw, ph: ph, direct: direct) else {
            return draw(box, color: color, size: size, scale: scale, inset: inset, align: align, space: space)
        }
        return LoomBitmap.draw(width: pw - 2 * c.x, height: ph - 2 * c.y, space: space, shareStride: true) { ctx in
            ctx.translateBy(x: CGFloat(-c.x), y: CGFloat(ph - c.y))
            ctx.scaleBy(x: scale, y: -scale)
            ctx.translateBy(x: o.width, y: o.height)
            TextLayer.drawText(box, in: ctx, bounds: CGRect(origin: .zero, size: size), color: color, inset: inset, align: align, backingScale: scale)
        }
    }

    static func raster(_ plan: Plan, box: TextBox, color: CGColor, scale: CGFloat, streamed: StreamedText? = nil, direct: Bool = false) -> CGImage? {
        if let streamed, let image = streamed.draw(box, plan) { return image }
        if plan.mode == 0 {
            return raster(box, color: color, size: plan.size, scale: scale, inset: plan.inset, align: plan.align, space: plan.key.space, direct: direct)
        }
        let o = box.outset
        guard plan.size.width > 0, plan.size.height > 0, let (pw, bh) = LoomRuntimeLimits.bitmap(width: plan.size.width, height: plan.size.height, scale: scale) else { return nil }
        let ph = bh + Int(o.height * 2 * scale)
        guard pw <= LoomRuntimeLimits.bitmapSide, ph <= LoomRuntimeLimits.bitmapSide, pw * ph <= LoomRuntimeLimits.bitmapPixels else { return nil }
        var my = 0
        if LoomBitmap.rowBytes(pw) * ph < LoomBitmap.ownedLimit, box.outset != TextLayer.outset || plan.size.height - box.size.height > 12, let ink = box.ink(), !ink.isEmpty {
            let at = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: plan.size), inset: plan.inset, align: plan.align), pad = box.smoothFonts(at: scale) ? TextBox.inkPad + 1 : TextBox.inkPad
            my = InkPixelSpan(from: (ink.minY + at.y + o.height) * scale, to: (ink.maxY + at.y + o.height) * scale, pad: pad).margin(in: ph) ?? 0
        }
        return LoomBitmap.draw(width: pw, height: ph - 2 * my, space: plan.key.space, shareStride: true) { ctx in
            ctx.translateBy(x: 0, y: CGFloat(ph - my))
            ctx.scaleBy(x: scale, y: -scale)
            ctx.translateBy(x: 0, y: o.height)
            TextLayer.drawText(box, in: ctx, bounds: CGRect(origin: .zero, size: plan.size), color: color, inset: plan.inset, align: plan.align, backingScale: scale)
        }
    }

    enum Drawing {
        case image(CGImage)
        case bands([StreamedText.Band])
    }

    private struct Job {
        let plan: Plan, box: TextBox, color: CGColor, scale: CGFloat, streamed: StreamedText?, banded: Bool, store: Bool, direct: Bool
        var completion: ((Drawing?) -> Void)?, layer: CALayer?
        var isActive: Bool { completion != nil || layer != nil }
        func draw() -> Drawing? {
            if banded, let bands = streamed?.drawBands(box, plan) { return .bands(bands) }
            return TextRasterizer.raster(plan, box: box, color: color, scale: scale, streamed: streamed, direct: direct).map(Drawing.image)
        }
        func deliver(_ drawing: Drawing?) {
            if let completion { completion(drawing) }
            else if let layer { if case .image(let image) = drawing { layer.contents = image } else { layer.contents = nil } }
        }
    }

    private struct LiveJob {
        let layer: LiveTextLayer
        let version: Int
        let raster: LiveTextLayer.Raster
    }

    private final class HostRaster {
        let layer: LiveTextLayer
        let version: Int
        var image: CGImage?

        init(layer: LiveTextLayer, version: Int) {
            self.layer = layer
            self.version = version
        }
    }

    var syncDepth = 0
    private var syncJobs: [Job] = [], liveJobs: [LiveJob] = [], hostRasters: [HostRaster] = []
    private var syncUnique: [Key: Int] = [:], syncFirst: [Int] = [], syncSlot: [Int] = []
    private var liveUnique: [LiveTextLayer.Key: Int] = [:], liveFirst: [Int] = [], liveSlot: [Int] = []
    private let hostRasterGroup = DispatchGroup()

    func beginSync() { syncDepth += 1 }

    func endSync() { drainSync() }

    func deferLive(_ layer: LiveTextLayer, _ raster: LiveTextLayer.Raster) -> Bool {
        guard syncDepth > 0 else { return false }
        if raster.box.key.host != nil {
            let pending = HostRaster(layer: layer, version: layer.version)
            queue.async(group: hostRasterGroup) { pending.image = raster.draw() }
            hostRasters.append(pending)
            return true
        }
        liveJobs.append(LiveJob(layer: layer, version: layer.version, raster: raster))
        return true
    }

    @inline(__always) private func drainSync() {
        syncDepth -= 1
        guard syncDepth == 0 else { return }
        if !syncJobs.isEmpty || !liveJobs.isEmpty { drawSyncJobs() }
        guard !hostRasters.isEmpty else { return }
        var hosted: [HostRaster] = []
        swap(&hosted, &hostRasters)
        hostRasterGroup.wait()
        for h in hosted { h.layer.finishContents(h.image, version: h.version) }
    }

    private func drawSyncJobs() {
        var taken: [Job] = [], live: [LiveJob] = [], first: [Int] = [], firstLive: [Int] = [], slot: [Int] = [], lSlot: [Int] = []
        swap(&taken, &syncJobs); swap(&live, &liveJobs); swap(&first, &syncFirst); swap(&firstLive, &liveFirst); swap(&slot, &syncSlot); swap(&lSlot, &liveSlot)
        defer {
            syncUnique.removeAll(keepingCapacity: syncUnique.capacity <= 256)
            liveUnique.removeAll(keepingCapacity: liveUnique.capacity <= 256)
            if syncSlot.isEmpty { slot.removeAll(keepingCapacity: slot.capacity <= 256); syncSlot = slot }
            if liveSlot.isEmpty { lSlot.removeAll(keepingCapacity: lSlot.capacity <= 256); liveSlot = lSlot }
            if syncFirst.isEmpty { first.removeAll(keepingCapacity: first.capacity <= 256); syncFirst = first }
            if liveFirst.isEmpty { firstLive.removeAll(keepingCapacity: firstLive.capacity <= 256); liveFirst = firstLive }
            if syncJobs.isEmpty { taken.removeAll(keepingCapacity: taken.capacity <= 128); syncJobs = taken }
            if liveJobs.isEmpty { live.removeAll(keepingCapacity: live.capacity <= 128); liveJobs = live }
        }
        if !taken.allSatisfy(\.isActive) { taken.removeAll { !$0.isActive } }
        if taken.isEmpty, live.isEmpty { return }
        if taken.count == 1, live.isEmpty {
            let job = taken[0]
            let drawing = LoomParallel.mapOffMain(1, queue: queue) { _ in job.draw() }[0]
            if job.store { keep(drawing, job.plan.key, box: job.box) }
            job.deliver(drawing)
            return
        }
        if syncUnique.capacity < taken.count { syncUnique.reserveCapacity(taken.count) }
        for (i, j) in taken.enumerated() {
            if !j.banded, let k = syncUnique[j.plan.key] { slot.append(k); continue }
            if !j.banded { syncUnique[j.plan.key] = first.count }
            slot.append(first.count); first.append(i)
        }
        let shared = first.count
        if !live.isEmpty {
            if liveUnique.capacity < live.count { liveUnique.reserveCapacity(live.count) }
            for (i, l) in live.enumerated() {
                if l.raster.box.key.host == nil, let key = l.layer.key {
                    if let k = liveUnique[key] { lSlot.append(k); continue }
                    liveUnique[key] = firstLive.count
                }
                lSlot.append(firstLive.count); firstLive.append(i)
            }
        }
        let drawings = LoomParallel.mapOffMain(shared + firstLive.count, queue: queue) { [taken, first, live, firstLive] k in
            k < shared ? taken[first[k]].draw() : live[firstLive[k - shared]].raster.draw().map(Drawing.image)
        }
        for (k, i) in first.enumerated() where taken[i].store { keep(drawings[k], taken[i].plan.key, box: taken[i].box) }
        for (i, j) in taken.enumerated() { j.deliver(drawings[slot[i]]) }
        for (i, l) in live.enumerated() {
            if case .image(let image) = drawings[shared + lSlot[i]] { l.layer.finishContents(image, version: l.version) }
            else { l.layer.finishContents(nil, version: l.version) }
        }
    }

    func hit(_ key: Key, box: TextBox) -> CGImage? {
        if let host = box.key.host as? RegisteredHostTextIdentity {
            guard let raster = host.raster, raster.key == key else { return nil }
            return raster.image
        }
        guard box.rasterized, let hit = cache.get(key, owner: box.rasterOwner) else { return nil }
        return hit
    }

    private func appendSync(_ job: Job) -> Int {
        let index = syncJobs.count
        syncJobs.append(job)
        return index
    }

    func deferDirect(_ plan: Plan, box: TextBox, color: CGColor, scale: CGFloat, store: Bool) -> Int? {
        rendered += 1
        guard syncDepth > 0, !box.rastersOnMain else { return nil }
        return appendSync(Job(plan: plan, box: box, color: color, scale: scale, streamed: nil, banded: false, store: store, direct: true, completion: nil, layer: nil))
    }

    func bindDeferred(_ index: Int, to layer: CALayer) { if syncJobs.indices.contains(index) { syncJobs[index].layer = layer } }

    func draw(_ plan: Plan, box: TextBox, color: CGColor, scale: CGFloat, async: Bool, streamed: StreamedText? = nil, banded: Bool = false, store: Bool = true, direct: Bool = false, completion: @escaping (Drawing?) -> Void) {
        rendered += 1
        let job = Job(plan: plan, box: box, color: color, scale: scale, streamed: streamed, banded: banded, store: store, direct: direct, completion: completion, layer: nil)
        if syncDepth > 0 && !box.rastersOnMain { _ = appendSync(job); return }
        let drawing = job.draw()
        if store { keep(drawing, plan.key, box: box) }
        completion(drawing)
    }
}

protocol LoomTextLayerHost: LoomEffectHost {
    var images: LoomImageSource? { get }
    var emojiLayers: NSHashTable<LoomInlineEmoji> { get }
    var inlineMediaLayers: NSHashTable<LoomInlineEmoji> { get }
    var spoilerLayers: NSHashTable<TextLayer> { get }
    var dustFrozen: Bool { get }
    var prefersSharedTextRasters: Bool { get }
    func inlineMediaAdded()
    func didDrawLiveText()
}

extension LoomInlineEmoji {
    func host(_ box: TextBox, in layer: CALayer, at origin: CGPoint, renderer: LoomTextLayerHost?, tint: CGColor, revealed: Bool) {
        if parent == nil { renderer?.emojiLayers.add(self) }
        let ink = box.hostInlineMediaTint ?? tint
        if update(box.emojiRects(), at: origin, in: layer, revealed: revealed, tint: ink, images: renderer?.images, themed: renderer?.theme.images,
                  host: renderer?.hostView, own: { LoomFramesLayer.inline($0, after: $1, size: $2, scale: layer.contentsScale, tint: ink) }) {
            renderer?.inlineMediaLayers.add(self)
            renderer?.inlineMediaAdded()
        }
    }
}

final class TextLayer: LoomLayer {
    var box: TextBox?
    private static let black = LoomTheme.rgb(0)
    var color: CGColor = TextLayer.black
    var inset = Insets()
    var align: Align = .start
    var renderedKey: TextRasterizer.Key?
    var generation = 0
    var selection: (range: NSRange, color: CGColor)? {
        didSet {
            if tileWork != nil, let box, box.key.host == nil, renderedKey?.box == box.serial { return }
            if selectsOverTiles {
                updateRectangularSelection()
                return
            }
            if let selection, let oldValue, selection.range == oldValue.range, selection.color == oldValue.color, image != nil || hasTiles { return }
            renderedKey = nil
            refresh()
        }
    }

    private var rectangularSelectionLayer: CAShapeLayer?

    static let outset = LoomTextOutset.standard
    var rasterOutset: CGSize { box?.outset ?? Self.outset }

    private(set) var revealed = false
    private var dust: [CAEmitterLayer] = []
    private final class RevealLayer: CALayer {
        var layoutKey: TextRasterizer.Key?, rasterOrigin = CGPoint.zero
    }
    private var revealing: RevealLayer?
    var dustFrozen = false {
        didSet {
            guard dustFrozen != oldValue, revealing == nil else { return }
            for d in dust { SpoilerDust.freeze(d, dustFrozen) }
        }
    }

    weak var renderer: LoomTextLayerHost?
    private var emoji: LoomInlineEmoji? { willSet { if newValue == nil { emoji?.removeAll() } } }

    override func commonInit() {
        super.commonInit()
        contentsGravity = .center
    }

    private(set) var glyphs: CALayer?

    private(set) weak var displayedBox: TextBox?
    private var streamed: StreamedText?

    private func setDisplayedBox(_ next: TextBox?, force: Bool = false) {
        guard force || displayedBox !== next else { return }
        displayedBox = next
        (renderer?.hostView as? LoomView)?.invalidateRenderedText()
    }

    var image: Any? {
        get { (glyphs ?? self).contents }
        set {
            dropBands()
            if newValue != nil, rectangularSelectionLayer != nil, glyphs == nil { liftGlyphs(true) }
            (glyphs ?? self).contents = newValue
            setDisplayedBox(newValue == nil ? nil : box)
        }
    }

    private func liftGlyphs(_ requested: Bool) {
        let lift = requested || (rectangularSelectionLayer != nil && glyphs != nil)
        guard lift != (glyphs != nil) else { return }
        if lift {
            let g = LoomLayer()
            g.anchorPoint = .zero
            g.contentsGravity = contentsGravity
            g.contentsScale = contentsScale
            g.frame = bounds
            g.contents = contents
            contents = nil
            addSublayer(g)
            for tile in tiles + bands { g.insertSublayer(tile, at: 0) }
            glyphs = g
        } else if let g = glyphs {
            glyphs = nil
            contentsGravity = g.contentsGravity
            contents = g.contents
            for tile in tiles + bands { insertSublayer(tile, at: 0) }
            g.removeFromSuperlayer()
        }
    }

    private var selectsOverTiles: Bool {
        hasTiles && box?.key.host == nil && displayedBox === box
    }

    private func updateRectangularSelection() {
        guard let box, selectsOverTiles, let selection, selection.range.length > 0 else {
            if let layer = rectangularSelectionLayer {
                rectangularSelectionLayer = nil
                layer.removeFromSuperlayer()
                liftGlyphs(false)
            }
            return
        }
        let origin = Self.origin(box, bounds: bounds, inset: inset, align: align)
        let path = CGMutablePath()
        for rect in box.selectionRects(selection.range, overTiles: true) {
            var line = rect.offsetBy(dx: origin.x, dy: origin.y)
            line.size.width = max(2, line.width)
            let clipped = line.intersection(bounds)
            if !clipped.isEmpty { path.addRect(clipped) }
        }
        LoomLayerTransaction.begin(animated: false)
        if contents != nil || !bands.isEmpty { liftGlyphs(true) }
        let layer = rectangularSelectionLayer ?? CAShapeLayer()
        let frame = path.isEmpty ? CGRect.zero : path.boundingBoxOfPath
        layer.bounds = frame
        layer.position = CGPoint(x: frame.midX, y: frame.midY)
        layer.path = path
        layer.fillColor = selection.color
        if rectangularSelectionLayer == nil {
            insertSublayer(layer, at: 0)
            rectangularSelectionLayer = layer
        }
        LoomLayerTransaction.commit()
    }

    private var gravityMode: UInt8 = 0

    private func applyGravity(_ mode: UInt8) {
        guard mode != gravityMode else { return }
        gravityMode = mode
        (glyphs ?? self).contentsGravity = TextRasterizer.Plan.gravity(mode)
    }

    private var cachedInkBox: UInt64?
    private var cachedInk: CGRect?

    private func boxInk(_ box: TextBox) -> CGRect? {
        if cachedInkBox != box.serial { cachedInk = box.planInk(); cachedInkBox = box.serial }
        return cachedInk
    }

    private var live: LiveTextLayer?, spareLive: LiveTextLayer?
    private var tileWork: DispatchWorkItem?
    private var tiles: [CALayer] = []
    var hasTiles: Bool { !tiles.isEmpty }
    private(set) var bands: [CALayer] = []
    private var stream: TextStream?
    private var shown: (size: CGSize, origin: CGPoint)?

    static var reducesMotion: () -> Bool = { LoomMotionPreferences.reduceMotion }

    static func drawsLive(_ box: TextBox, color: CGColor, space: CGColorSpace) -> Bool {
        guard space !== LoomRasterSpace.sRGB || !box.emojis.isEmpty, box.spoilers.isEmpty, box.images.isEmpty, box.backgrounds.isEmpty, box.quotes.isEmpty, LoomRasterSpace.isChromatic(color), let ink = box.singleInk else { return false }
        if let ink, !box.emojis.isEmpty ? !TextLayer.sameInk(ink, color) : true { return false }
        return true
    }

    static var drawsIntoStores = true

    static func storable(_ box: TextBox) -> Bool {
        drawsIntoStores && box.spoilers.isEmpty && box.images.isEmpty && box.backgrounds.isEmpty && box.quotes.isEmpty && box.emojis.isEmpty && box.singleInk != nil
    }

    private var textChanges: UInt8 = 0
    private var configuredInk = 0
    var changesText: Bool { textChanges >= 2 }

    private func storesLive(_ box: TextBox) -> Bool {
        guard !changesText, TextLayer.storable(box) else { return false }
        if let drawn = live?.box, drawn !== box, drawn.key.text != box.key.text || drawn.key.spans != box.key.spans {
            textChanges += 1
            if changesText { return false }
        }
        if let other = box.liveLayer, other !== self, other.box === box, let k = other.live?.key,
           k.ink == box.inkVersion, k.scale == contentsScale,
           (k.color === color || k.color == color), (k.space === rasterSpace || k.space == rasterSpace),
           (other.bounds.size == bounds.size && other.inset == inset && other.align == align) || k == liveSpec(box).key { return false }
        box.liveLayer = self
        return true
    }

    var hasGlyphs: Bool { image != nil || contents != nil || live != nil || hasTiles || !bands.isEmpty }

    static func sameInk(_ a: CGColor, _ b: CGColor) -> Bool {
        let space = LoomRasterSpace.sRGB
        guard let x = a.converted(to: space, intent: .defaultIntent, options: nil)?.components, let y = b.converted(to: space, intent: .defaultIntent, options: nil)?.components, x.count == y.count else { return false }
        return zip(x, y).allSatisfy { abs($0 - $1) < 0.5 / 255 }
    }

    static func liveFrame(_ box: TextBox, bounds: CGRect, inset: Insets, align: Align, ink: CGRect?? = nil) -> (frame: CGRect, at: CGPoint) {
        let o = box.outset
        let full = bounds.insetBy(dx: -o.width, dy: -o.height)
        let at = TextLayer.origin(box, bounds: bounds, inset: inset, align: align)
        var r = CGRect(origin: at, size: box.size)
        if let ink = ink ?? box.ink(), !ink.isEmpty { r = box.piece != nil ? ink.offsetBy(dx: at.x, dy: at.y) : r.union(ink.offsetBy(dx: at.x, dy: at.y)) }
        r = r.insetBy(dx: -o.width, dy: -o.height)
        let minX = r.minX.rounded(.down), minY = r.minY.rounded(.down)
        let snapped = CGRect(x: minX, y: minY, width: r.maxX.rounded(.up) - minX, height: r.maxY.rounded(.up) - minY).intersection(full)
        return (snapped.isNull || snapped.isEmpty ? full : snapped, at)
    }

    private func liveSpec(_ box: TextBox) -> (frame: CGRect, key: LiveTextLayer.Key) {
        LiveTextLayer.spec(box, bounds: bounds, inset: inset, align: align, color: color, scale: contentsScale, space: rasterSpace, ink: .some(boxInk(box)))
    }

    private func usesLiveBacking(_ box: TextBox) -> Bool {
        guard glyphs == nil, shader == nil else { return false }
        return box.piece != nil || TextLayer.drawsLive(box, color: color, space: rasterSpace) || (renderer?.prefersSharedTextRasters != true && storesLive(box))
    }

    private func showLive(_ box: TextBox, below overlay: CALayer? = nil) {
        let l = live ?? spareLive ?? LiveTextLayer()
        if live == nil {
            if let overlay { insertSublayer(l, below: overlay) } else { addSublayer(l) }
            live = l; spareLive = nil
        }
        dropBands()
        if contents != nil { contents = nil }
        if l.contentsScale != contentsScale { l.contentsScale = contentsScale }
        l.updateSelection(selection, box: box, bounds: bounds, inset: inset, align: align)
        if l.box === box, l.boundsSize == bounds.size, l.inset == inset, l.align == align,
           let k = l.key, k.ink == box.inkVersion, k.scale == contentsScale,
           (k.color === color || k.color == color), (k.space === rasterSpace || k.space == rasterSpace) { return }
        l.boundsSize = bounds.size; l.inset = inset; l.align = align
        if l.install(box, liveSpec(box)) { renderer?.didDrawLiveText(); setDisplayedBox(box) }
    }

    override func render(in context: CGContext) {
        if !showingOneImage({ super.render(in: context) }) { super.render(in: context) }
    }

    func showingOneImage(_ body: () -> Void) -> Bool {
        guard contents == nil, let picture = wholePicture else { return false }
        let hidden = bands.filter { !$0.isHidden }
        LoomLayerTransaction.begin(animated: false)
        hidden.forEach { $0.isHidden = true }
        contents = picture
        body()
        contents = nil
        hidden.forEach { $0.isHidden = false }
        LoomLayerTransaction.commit()
        return true
    }

    private var wholePicture: CGImage? {
        guard glyphs == nil, bands.contains(where: { !$0.isHidden }) else { return nil }
        return StreamedText.join(bands.compactMap { $0.contents.map { $0 as! CGImage } }, space: renderedKey?.space ?? rasterSpace)
    }

    private func dropLive() {
        guard let l = live else { return }
        l.removeFromSuperlayer()
        live = nil
        if let b = l.box, b.liveLayer === self { b.liveLayer = nil }
        l.clear()
        spareLive = l
    }

    func keepsReveal(_ next: TextBox?) -> Bool {
        if box === next { return true }
        guard let box, let next, box.string == next.string, box.spoilers == next.spoilers else { return false }
        if !box.images.isEmpty || !next.images.isEmpty {
            let current = zip(box.images, box.imageNames).lazy.filter { box.isSpoiler($0.0.range) }
            let replacement = zip(next.images, next.imageNames).lazy.filter { next.isSpoiler($0.0.range) }
            guard current.elementsEqual(replacement, by: { $0.0.range == $1.0.range && $0.1 == $1.1 }) else { return false }
        }
        if box.emojis.isEmpty && next.emojis.isEmpty { return true }
        func covered(_ emoji: (range: NSRange, id: String)) -> Bool {
            box.isSpoiler(emoji.range)
        }
        return box.emojis.lazy.filter(covered).elementsEqual(next.emojis.lazy.filter(covered), by: ==)
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        let newBox = (e.textLayout as? TextBox)?.piece(for: e.style.glyphRange, keeping: box)
        let keepsColor = configured && newBox === box && newBox?.ownsEveryColor == true && configuredInk == newBox?.inkVersion
        configuredInk = newBox?.inkVersion ?? 0
        let c = keepsColor ? color : theme.color(e.effectiveForeground, default: "text")
        if selection != nil, newBox?.string != box?.string { selection = nil }
        if revealed, !keepsReveal(newBox) {
            revealed = false
            clearSpoilerLayers()
        }
        let style = e.style
        let transition = style.contentTransition
        if transition != "stream", stream != nil { dropStream() }
        if !transition.isEmpty, configured, newBox?.string != box?.string {
            if transition == "stream" {
                updateStream(from: box, to: newBox, inset: style.padding, align: style.textAlign)
            } else if let swap = LoomContentTransition.text(transition, from: (box?.string ?? "") as String, to: (newBox?.string ?? "") as String, reducesMotion: TextLayer.reducesMotion()) {
                add(CATransition(swap), forKey: kCATransition)
            }
            syncOnce = true
        }
        if let box, let newBox, box !== newBox, displayedBox === box, selection == nil, newBox.hasSameHostInk(as: box) {
            if renderedKey?.box == box.serial { renderedKey?.box = newBox.serial }
            if let live, live.box === box { live.box = newBox; live.key?.box = newBox.serial }
            setDisplayedBox(newBox)
        }
        box = newBox
        configured = true
        color = c
        inset = style.padding
        align = style.textAlign
        pathSpec = LoomTextPathSpec(style.alongPath)
        updatePathLetters()
        liftGlyphs(pathLetters != nil)
        glyphs?.opacity = pathLetters == nil ? 1 : 0
        updateRectangularSelection()
        refresh()
    }

    func layoutAttachments() {
        if let g = glyphs, g.frame != bounds { g.frame = bounds }
        updateRectangularSelection()
        if pathSpec != nil || pathLetters != nil { updatePathLetters() }
    }

    private(set) var pathLetters: TextPathLetters?
    private var pathSpec: LoomTextPathSpec?

    private func updatePathLetters() {
        guard let spec = pathSpec, let box, bounds.width > 0, bounds.height > 0 else {
            if let current = pathLetters {
                pathLetters = nil
                current.remove()
            }
            return
        }
        var carried: CGFloat = 0
        if let current = pathLetters, !current.matches(box, color, bounds.size, contentsScale) || !current.builtFor(spec) || current.moves == TextLayer.reducesMotion() {
            carried = current.travelled(spec) ?? 0
            pathLetters = nil
            current.remove()
        }
        if pathLetters == nil {
            guard let made = TextPathLetters(box: box, spec: spec, color: color, bounds: bounds, scale: contentsScale, inset: inset, align: align, space: rasterSpace) else { return }
            LoomLayerTransaction.begin(animated: false)
            addSublayer(made.container)
            LoomLayerTransaction.commit()
            pathLetters = made
        }
        pathLetters?.place(spec, bounds: bounds, animate: !TextLayer.reducesMotion(), carried: carried)
    }

    private func dropStream() {
        stream?.finish()
        stream = nil
        removeAnimation(forKey: kCATransition)
    }

    private func updateStream(from old: TextBox?, to new: TextBox?, inset newInset: Insets, align newAlign: Align) {
        let interrupted = stream?.visiblePrefix
        dropStream()
        guard !TextLayer.reducesMotion(), let old, let new, let shown, let parent = superlayer, mask == nil,
              !hasTiles, selection == nil, shader == nil, !revealed else { return }
        if interrupted == nil, LoomStreamedText.isNumericUpdate(old.string as String, new.string as String) {
            if let fade = LoomContentTransition.text("stream", from: old.string as String, to: new.string as String, reducesMotion: false) { add(CATransition(fade), forKey: kCATransition) }
            return
        }
        guard TextStream.supports(old), TextStream.supports(new) else { return }
        let oldBounds = CGRect(origin: .zero, size: shown.size)
        let planned = LoomTextStreamPlan.Transition(
            old: old.string as String, new: new.string as String, aligned: align == .start && newAlign == .start,
            hasRightToLeft: [old, new].contains { $0.lines.first?.containsRightToLeft == true },
            oldSize: shown.size, newSize: bounds.size, oldOutset: old.outset, newOutset: new.outset, interrupted: interrupted
        ) { isOld, prefix in
            let (box, rect, pad, textAlign) = isOld ? (old, oldBounds, inset, align) : (new, bounds, newInset, newAlign)
            guard let line = box.lines.first, let origin = box.origins.first else { return nil }
            return (TextLayer.origin(box, bounds: rect, inset: pad, align: textAlign).x + origin.x, line.caret(at: prefix).primary)
        }
        let outgoing = planned.outgoingSuffix.flatMap { suffix in
            TextRasterizer.draw(old, color: color, size: shown.size, scale: contentsScale, inset: inset, align: align, space: rasterSpace).map {
                let origin = animation(forKey: "position") == nil ? shown.origin : frame.origin
                return TextStream.outgoing($0, in: CGRect(origin: origin, size: shown.size), suffix: suffix, scale: contentsScale)
            }
        }
        let transition = TextStream()
        stream = transition
        transition.run(on: self, in: parent, plan: planned.plan, outgoing: outgoing, interrupted: interrupted != nil) { [weak self, weak transition] in
            guard let self, self.stream === transition else { return }
            self.stream = nil
        }
    }

    private var syncOnce = false
    private var configured = false

    private func dropTiles() {
        guard tileWork != nil || hasTiles else { return }
        tileWork?.cancel()
        tileWork = nil
        if hasTiles { setDisplayedBox(nil, force: true) }
        for tile in tiles { tile.removeFromSuperlayer() }
        tiles.removeAll(keepingCapacity: true)
        if rectangularSelectionLayer != nil { updateRectangularSelection() }
    }

    private func dropBands() {
        guard !bands.isEmpty else { return }
        streamed?.forget()
        for band in bands { band.removeFromSuperlayer() }
        bands.removeAll()
        setDisplayedBox(nil, force: true)
    }

    private func bandOrigin(_ box: TextBox, _ plan: TextRasterizer.Plan) -> CGPoint? {
        guard glyphs == nil, shader == nil else { return nil }
        return StreamedText.origin(box, plan, in: bounds.size)
    }

    private func showBands(_ drawn: [StreamedText.Band], at origin: CGPoint, scale: CGFloat) {
        var shown = bands
        StreamedText.show(drawn, on: self, layers: &shown, at: origin, scale: scale)
        bands = shown
        setDisplayedBox(box)
    }

    private func canTileParagraph(_ box: TextBox, height: Int) -> Bool {
        renderer?.trust == .app && height <= 8 * TextRasterizer.tileHeight &&
            glyphs == nil && shader == nil &&
            !box.key.secret && box.key.spans.isNull && box.key.markdown.isEmpty && !box.themed &&
            box.piece == nil && !box.rastersOnMain && Self.storable(box)
    }

    @inline(__always)
    private func refreshTilesIfNeeded(_ box: TextBox, size: CGSize, scale: CGFloat) -> Bool {
        guard (size.height + box.outset.height * 2) * scale > CGFloat(LoomRuntimeLimits.bitmapSide - 1),
              let pixels = TextRasterizer.tallBitmap(size: size, scale: scale, outset: box.outset),
              box.key.host != nil || canTileParagraph(box, height: pixels.height) else {
            if tileWork != nil || hasTiles {
                invalidateRaster()
                dropTiles()
            }
            return false
        }
        let key = TextRasterizer.key(box, color, size, scale, inset, align, rasterSpace)
        if key != renderedKey || (tileWork == nil && !hasTiles) { refreshTiles(box, key: key, pixels: pixels) }
        return true
    }

    private func refreshTiles(_ box: TextBox, key: TextRasterizer.Key, pixels: (width: Int, height: Int)) {
        renderedKey = key
        generation += 1
        let currentGeneration = generation
        let spoiler: TextBox.SpoilerMode = revealed && revealing == nil ? .shown : .hidden
        tileWork?.cancel()
        let paintSelection = box.key.host != nil ? selection : nil
        tileWork = TextRasterizer.shared.drawTiles(box, key: key, pixels: pixels, selection: paintSelection, spoiler: spoiler) { [weak self, weak box] images in
            guard let self, let box, self.generation == currentGeneration, self.box === box else { return }
            if box.key.host == nil, images.isEmpty || self.renderer?.trust != .app {
                self.tileWork = nil
                self.renderedKey = nil
                return
            }
            self.dropTiles()
            self.dropLive()
            self.image = nil
            guard !images.isEmpty else { self.renderedKey = nil; return }
            let host = self.glyphs ?? self
            for (frame, image) in images {
                let tile = CALayer()
                tile.anchorPoint = .zero
                tile.frame = frame
                tile.contentsScale = key.scale
                tile.contents = image
                host.insertSublayer(tile, at: 0)
                self.tiles.append(tile)
            }
            self.displayedBox = box
            if box.key.host == nil { self.updateRectangularSelection() }
            (self.renderer?.hostView as? LoomView)?.invalidateRenderedText()
        }
    }

    private func invalidateRaster() {
        generation += 1
        renderedKey = nil
    }

    private func refreshSynchronously() {
        renderedKey = nil
        syncOnce = true
        refresh()
    }

    func refresh() {
        let sync = syncOnce
        syncOnce = false
        if displayedBox == nil || displayedBox !== box {
            streamed = displayedBox.map { box?.continues($0) == true } == true ? streamed ?? StreamedText() : nil
        }
        let size = bounds.size
        shown = box != nil && size.width > 0 && size.height > 0 ? (size, frame.origin) : nil
        guard let box = box, size.width > 0, size.height > 0 else {
            generation += 1
            dropLive()
            dropTiles()
            clearSpoilerLayers()
            emoji = nil
            image = nil
            renderedKey = nil
            return
        }
        let scale = contentsScale
        if let g = glyphs, g.contentsScale != scale { g.contentsScale = scale }
        if box.emojis.isEmpty { emoji = nil }
        else {
            let media = emoji ?? LoomInlineEmoji()
            emoji = media
            media.host(box, in: self, at: Self.origin(box, bounds: bounds, inset: inset, align: align), renderer: renderer, tint: color, revealed: revealed)
        }
        let liveSelection = selection != nil && box.key.host == nil && box.spoilers.isEmpty
            && TextRasterizer.bitmapSize(size, scale: scale, outset: box.outset) == nil && usesLiveBacking(box)
        if (selection != nil && !liveSelection) || !box.spoilers.isEmpty {
            applyGravity(0)
            if box.hostDecoration?.drawsLiveWithConcealedSpoilers == true, selection == nil, !revealed,
               revealing == nil, glyphs == nil, shader == nil, !holdsEmoji {
                invalidateRaster()
                dropTiles()
                showLive(box, below: dust.first)
            } else if !refreshTilesIfNeeded(box, size: size, scale: scale) {
                invalidateRaster()
                dropLive()
                image = TextRasterizer.draw(box, color: color, size: size, scale: scale, inset: inset, align: align, space: rasterSpace, selection: selection, spoiler: revealed && revealing == nil ? .shown : .hidden)
            }
            updateDust(box)
            return
        }
        if !dust.isEmpty { removeDust() }
        if liveSelection || usesLiveBacking(box) {
            if tileWork != nil || hasTiles { dropTiles() }
            invalidateRaster()
            showLive(box)
            return
        }
        if refreshTilesIfNeeded(box, size: size, scale: scale) { return }
        let leavesLive = live != nil
        if leavesLive { dropLive(); renderedKey = nil }
        let plan = TextRasterizer.plan(box, color: color, size: size, scale: scale, inset: inset, align: align, space: rasterSpace, ink: { self.boxInk(box) })
        applyGravity(plan.mode)
        guard plan.key != renderedKey || !bands.isEmpty && bandOrigin(box, plan) == nil else { return }
        let origin = streamed != nil && StreamedText.fillsBands(box, plan) ? bandOrigin(box, plan) : nil
        if streamed != nil, let renderedKey { TextRasterizer.shared.discard(renderedKey) }
        renderedKey = plan.key
        generation += 1
        if let hit = TextRasterizer.shared.hit(plan.key, box: box) {
            image = hit
            return
        }
        let g = generation
        TextRasterizer.shared.draw(plan, box: box, color: color, scale: scale, async: TextRasterizer.shared.asyncEnabled && !sync && !leavesLive,
                                   streamed: streamed, banded: origin != nil) { drawing in
            guard self.generation == g else { return }
            switch drawing {
            case .bands(let bands):
                guard let origin = self.bandOrigin(box, plan) ?? origin, self.glyphs == nil, self.shader == nil else {
                    self.refreshSynchronously()
                    return
                }
                self.showBands(bands, at: origin, scale: scale)
            case .image(let image): self.image = image
            case nil: self.image = nil
            }
        }
    }

    static func origin(_ box: TextBox, bounds: CGRect, inset: Insets, align: Align) -> CGPoint {
        let content = CGRect(x: inset.leading, y: inset.top, width: bounds.width - inset.horizontal, height: bounds.height - inset.vertical)
        let spare = content.width - box.size.width, center = spare / 2
        let dx = align == .center ? (box.key.smooth && box.key.host == nil ? center : center.rounded()) : align == .end ? spare : 0
        let dy = max(0, ((content.height - box.size.height) / 2).rounded())
        return CGPoint(x: content.minX + max(0, dx), y: content.minY + dy)
    }

    static func drawText(_ box: TextBox, in ctx: CGContext, bounds: CGRect, color: CGColor, inset: Insets, align: Align, backingScale: CGFloat = 1, selection: (range: NSRange, color: CGColor)? = nil, spoiler: TextBox.SpoilerMode = .hidden, within lines: ClosedRange<CGFloat>? = nil) {
        let o = origin(box, bounds: bounds, inset: inset, align: align)
        ctx.translateBy(x: bounds.minX + o.x, y: bounds.minY + o.y)
        box.draw(in: ctx, color: color, height: box.size.height, backingScale: backingScale, selection: selection, spoiler: spoiler, isolated: true, within: lines)
    }

    private func updateReveal(_ overlay: RevealLayer, box: TextBox, key: TextRasterizer.Key) {
        let previous = overlay.layoutKey
        overlay.layoutKey = key
        let origin = TextLayer.origin(box, bounds: bounds, inset: key.inset, align: key.align)
        if let previous, previous.box == key.box, previous.ink == key.ink, previous.scale == key.scale,
           previous.color == key.color, previous.space == key.space,
           box.size.width <= min(previous.size.width - previous.inset.horizontal, key.size.width - key.inset.horizontal),
           box.size.height <= min(previous.size.height - previous.inset.vertical, key.size.height - key.inset.vertical) {
            overlay.position = CGPoint(x: origin.x - overlay.rasterOrigin.x, y: origin.y - overlay.rasterOrigin.y)
            return
        }
        overlay.rasterOrigin = origin
        if previous?.scale != key.scale { overlay.contentsScale = key.scale }
        overlay.frame = bounds
        overlay.contents = TextRasterizer.draw(box, color: key.color, size: key.size, scale: key.scale, inset: key.inset, align: key.align, space: key.space, spoiler: .only)
    }

    private func updateDust(_ box: TextBox) {
        let key = revealing.map { _ in TextRasterizer.key(box, color, bounds.size, contentsScale, inset, align, rasterSpace) }
        if let key, revealing?.layoutKey == key { return }
        guard revealing != nil || (!revealed && !box.spoilers.isEmpty) else { return removeDust() }
        let o = TextLayer.origin(box, bounds: bounds, inset: inset, align: align)
        LoomLayerTransaction.begin(animated: false)
        let moving = revealing?.layoutKey?.box == box.serial && revealing?.layoutKey?.color == color
        if let revealing, let key { updateReveal(revealing, box: box, key: key) }
        if revealing == nil, dust.isEmpty, let r = renderer { r.spoilerLayers.add(self); dustFrozen = r.dustFrozen }
        Self.placeDust(&dust, in: self, box: box, at: o, color: color, frozen: dustFrozen, adding: revealing == nil, moving: moving)
        LoomLayerTransaction.commit()
    }

    static func placeDust(_ dust: inout [CAEmitterLayer], in parent: CALayer, box: TextBox, at origin: CGPoint, color: CGColor, frozen: Bool, adding: Bool = true, moving: Bool = false) {
        let rects = box.spoilerRects()
        while dust.count > rects.count { dust.removeLast().retireFromSuperlayer() }
        while adding, dust.count < rects.count {
            let layer = SpoilerDust.make()
            SpoilerDust.freeze(layer, frozen)
            parent.addSublayer(layer)
            dust.append(layer)
        }
        for (layer, area) in zip(dust, rects) {
            let rect = area.offsetBy(dx: origin.x, dy: origin.y)
            if moving { layer.position = rect.origin }
            else { SpoilerDust.update(layer, rect: rect, color: box.hostSpoilerColor ?? color) }
        }
    }

    private var holdsEmoji: Bool { emoji?.isEmpty == false }

    private func removeDust() {
        while let layer = dust.popLast() { layer.retireFromSuperlayer() }
    }

    private static let emojiRevealKey = "loom.emojiReveal"

    private func clearSpoilerLayers() {
        if let revealing {
            revealing.removeFromSuperlayer()
            self.revealing = nil
            emoji?.layers.forEach { $0.layer.removeAnimation(forKey: TextLayer.emojiRevealKey) }
        }
        removeDust()
    }

    func reveal() {
        guard let box = box, !box.spoilers.isEmpty, !revealed else { return }
        revealed = true
        (renderer?.hostView as? LoomView)?.invalidateRenderedText()
        let overlay = RevealLayer()
        overlay.anchorPoint = .zero
        overlay.contentsGravity = .center
        updateReveal(overlay, box: box, key: TextRasterizer.key(box, color, bounds.size, contentsScale, inset, align, rasterSpace))
        LoomLayerTransaction.begin(animated: false)
        CATransaction.setCompletionBlock { [weak self, weak overlay] in
            guard let self = self, let overlay = overlay, self.revealing === overlay else { return }
            self.clearSpoilerLayers()
            self.renderedKey = nil
            self.refresh()
        }
        for d in dust {
            let from = d.presentation()?.opacity ?? d.opacity
            d.opacity = 0
            SpoilerDust.fade(d, from: from, to: 0, duration: SpoilerDust.hideDuration, curve: .easeOut)
        }
        if let emoji, emoji.hasConcealed {
            let fade = CABasicAnimation("opacity", from: Float(0), to: Float(1), seconds: SpoilerDust.revealDuration, curve: .init(name: .easeInEaseOut))
            if emoji.reveal({ $0.add(fade, forKey: TextLayer.emojiRevealKey) }) { renderer?.inlineMediaAdded() }
        }
        addSublayer(overlay)
        revealing = overlay
        SpoilerDust.fade(overlay, from: 0, to: 1, duration: SpoilerDust.revealDuration, curve: .easeInEaseOut)
        LoomLayerTransaction.commit()
        box.hostSpoilerReveal?()
    }
}

final class LiveTextLayer: LoomMotionLayer {
    static func removeAll(from layer: CALayer) {
        for case let ink as LiveTextLayer in layer.sublayers ?? [] { ink.removeFromSuperlayer() }
    }

    struct Key: Hashable {
        var box: UInt64
        let ink: Int, color: CGColor, size: CGSize, scale: CGFloat, offset: CGPoint, space: CGColorSpace

        func hash(into h: inout Hasher) {
            h.combine(box)
            h.combine(size.width); h.combine(size.height)
            h.combine(offset.x); h.combine(offset.y)
        }

        static func == (l: Key, r: Key) -> Bool {
            l.box == r.box && l.ink == r.ink && l.size == r.size && l.scale == r.scale && l.offset == r.offset
                && (l.color === r.color || l.color == r.color) && (l.space === r.space || l.space == r.space)
        }
    }

    var key: Key?
    private var selectionLayer: CAShapeLayer?
    var boundsSize: CGSize = .zero
    var inset = Insets()
    var align: Align = .start
    var version = 0
    weak var box: TextBox?
    var color: CGColor = LoomTheme.rgb(0)
    var offset: CGPoint = .zero

    override init() {
        super.init()
        anchorPoint = .zero
    }

    override init(layer: Any) {
        super.init(layer: layer)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func action(forKey event: String) -> CAAction? { NSNull() }

    func updateSelection(_ selection: (range: NSRange, color: CGColor)?, box: TextBox, bounds: CGRect, inset: Insets, align: Align) {
        guard let selection, selection.range.length > 0 else {
            clearSelection()
            return
        }
        let origin = TextLayer.origin(box, bounds: bounds, inset: inset, align: align)
        let path = CGMutablePath()
        for rect in box.selectionRects(selection.range, maxY: bounds.maxY - origin.y) {
            var line = rect.standardized.offsetBy(dx: origin.x, dy: origin.y)
            line.size.width = max(2, line.width)
            let clipped = line.intersection(bounds)
            if !clipped.isEmpty { path.addRect(clipped) }
        }
        let frame = path.boundingBoxOfPath
        guard !frame.isEmpty, LoomRuntimeLimits.isSane(frame) else {
            clearSelection()
            return
        }
        let layer = selectionLayer ?? CAShapeLayer()
        LoomLayerTransaction.begin(animated: false)
        layer.bounds = frame
        layer.position = CGPoint(x: frame.midX, y: frame.midY)
        layer.path = path
        layer.fillColor = selection.color
        if selectionLayer == nil {
            superlayer?.insertSublayer(layer, below: self)
            selectionLayer = layer
        }
        LoomLayerTransaction.commit()
    }

    private func clearSelection() {
        guard let selectionLayer else { return }
        selectionLayer.removeFromSuperlayer()
        self.selectionLayer = nil
    }

    func clear() {
        clearSelection()
        key = nil
        box = nil
        version &+= 1
        contents = nil
        if isHidden { isHidden = false }
    }

    struct Raster {
        let box: TextBox
        let color: CGColor
        let offset: CGPoint
        let scale: CGFloat
        let width, height: Int
        let space: CGColorSpace

        func draw() -> CGImage? {
            func paint(_ ctx: CGContext) {
                ctx.concatenate(CGAffineTransform(a: scale, b: 0, c: 0, d: -scale, tx: offset.x * scale, ty: CGFloat(height) - offset.y * scale))
                box.draw(in: ctx, color: color, height: box.size.height, backingScale: scale, isolated: true)
            }
            if LoomBitmap.rowBytes(width) * height < LoomBitmap.ownedLimit {
                return LoomBitmap.draw(width: width, height: height, space: space, shareStride: true, paint)
            }
            guard let ctx = LoomRasterSpace.context(width: width, height: height, space: space) else { return nil }
            paint(ctx)
            return ctx.makeImage()
        }
    }

    static func spec(_ box: TextBox, bounds: CGRect, inset: Insets, align: Align, color: CGColor, scale: CGFloat, space: CGColorSpace, ink: CGRect?? = nil) -> (frame: CGRect, key: Key) {
        let (frame, at) = TextLayer.liveFrame(box, bounds: bounds, inset: inset, align: align, ink: ink)
        let offset = CGPoint(x: at.x - frame.minX, y: at.y - frame.minY)
        return (frame, Key(box: box.serial, ink: box.inkVersion, color: color, size: frame.size, scale: scale, offset: offset, space: space))
    }

    func install(_ text: TextBox, _ spec: (frame: CGRect, key: Key)) -> Bool {
        if frame != spec.frame { frame = spec.frame }
        guard key != spec.key || box !== text else { return false }
        key = spec.key; box = text; color = spec.key.color; offset = spec.key.offset
        version &+= 1
        prepareContents(space: spec.key.space)
        return true
    }

    func prepareContents(space: CGColorSpace) {
        let scale = contentsScale
        if let box, box.emojis.isEmpty, !box.rastersOnMain,
           let size = LoomRuntimeLimits.bitmap(width: bounds.width, height: bounds.height, scale: scale),
           CGFloat(size.width) == bounds.width * scale, CGFloat(size.height) == bounds.height * scale {
            let raster = Raster(box: box, color: color, offset: offset, scale: scale, width: size.width, height: size.height, space: space)
            if TextRasterizer.shared.deferLive(self, raster) { return }
            if box.key.host == nil, let image = raster.draw() { contents = image; return }
        }
        setNeedsDisplay()
        displayIfNeeded()
    }

    func finishContents(_ image: CGImage?, version expected: Int) {
        guard version == expected else { return }
        if let image { contents = image; return }
        setNeedsDisplay()
        displayIfNeeded()
    }

    override func draw(in ctx: CGContext) {
        guard let box = box else { return }
        if !contentsAreFlipped() {
            ctx.concatenate(CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: bounds.height))
        }
        ctx.translateBy(x: offset.x, y: offset.y)
        box.draw(in: ctx, color: color, height: box.size.height, backingScale: contentsScale, isolated: true)
    }
}

protocol LoomImageLayerHost: LoomEffectHost {
    var imagesReleased: Bool { get }
    var rescaling: Bool { get }
    var postponesImages: Bool { get }
    var distantImagesResize: Bool { get }
    func trackImagePriority(_ image: ImageLayer)
    func untrackImagePriority(_ image: ImageLayer)
    func noteShown(imageNamed name: String)
    func postpone(_ image: ImageLayer)
}

enum LoomCheckboxControl {
    static func imageSize(_ frame: CGSize) -> CGSize { frame == .zero ? CGSize(width: 20, height: 20) : frame }
}

final class ImageLayer: LoomLayer, LoomPostponableImage {
    var showsPicture: Bool { contents != nil }
    var shrinks: Bool { picture.shrinks }
    static let placeholderName = "loom.imagePlaceholder"
    static let fullCenter = CGRect(x: 0, y: 0, width: 1, height: 1)
    private static let iconFadeKey = "loomIconFadeIn"

    weak var imageRenderer: LoomImageLayerHost?
    private(set) var picture = LoomSourceImageState<CGImage>()
    var postponed: (key: LoomSourceImageKey, resized: Bool)? {
        get { picture.postponed }
        set { picture.postponed = newValue }
    }

    func updateViewportPriority(_ visible: Bool) -> Bool { request?.setViewportPriority(visible) == true }

    var isReady: Bool {
        guard let key = postponed?.key, let source else { return false }
        return ImageLayer.isReady(key, in: source)
    }

    private static func isReady(_ k: LoomSourceImageKey, in source: LoomImageSource) -> Bool {
        source.hasReadyImage(k.name, size: CGSize(width: k.width, height: k.height), scale: k.scale, options: k.options ?? LoomImageOptions())
    }

    struct RenderKey: Hashable {
        let name: String
        let width, height: CGFloat
        let color: UInt64
        let scale: CGFloat
        let weight: String?
        var imageScale: CGFloat = 0
        var symbolsOnly = false
        var space: CGColorSpace?
        var mode: String?
        var tint: UInt64?
        var symbolSize: CGFloat = 0
        var symbolRaster = false, symbolFallback = false, hidesMissingSymbol = false
        var gray = false, original = false, greyTint = false
        var icons = 0
    }

    static let cache = LoomImageCache<RenderKey>(byteLimit: 16 << 20, countLimit: 512)
    static let placeholders = LoomImageCache<RenderKey>(byteLimit: 1 << 20, countLimit: 128)

    static func colorKey(_ c: CGColor) -> UInt64 {
        var v: UInt64 = 0
        for comp in c.components ?? [] { v = v &* 1_000_003 &+ UInt64(max(0, min(1, comp)) * 65535) }
        return v
    }
    private var plainKey: RenderKey?
    var sourceKey: LoomSourceImageKey? { picture.key }
    private var sourceTint: CGColor?

    struct Fixed {
        let mode: String
        let color: UInt64
        let scale, imageScale: CGFloat
        let space: CGColorSpace?
        let tint: UInt64?
        let gray, greyTint: Bool
        let icons: Int
    }
    private var fixed: Fixed?
    static var themedNames: [String: Bool] = [:]

    static func noteThemed(_ name: String, _ themed: Bool) {
        if themedNames.count >= 1024 { themedNames.removeAll(keepingCapacity: true) }
        themedNames[name] = themed
    }
    weak var source: LoomImageSource?
    private var request: LoomImageRequest?
    private var generation = 0
    private var deliveredNow = false
    private var notedName: String?
    private(set) var offersShown = true
    var released: Bool { picture.released }

    var isSourceBacked: Bool { picture.key != nil }

    private var shownTint: UInt64?

    override func commonInit() {
        super.commonInit()
        edgeAntialiasingMask = []
    }

    func reset(keepContents: Bool = false) {
        endRequest()
        picture = .init()
        if plainKey != nil, contentsCenter != ImageLayer.fullCenter { contentsCenter = ImageLayer.fullCenter }
        fixed = nil
        plainKey = nil
        if !keepContents, contents != nil { contents = nil }
        shownTint = nil
    }

    var releasableImage: CGImage? {
        guard picture.canRelease, source != nil, let shown = contents else { return nil }
        let object = shown as AnyObject
        guard CFGetTypeID(object) == CGImage.typeID else { return nil }
        return (object as! CGImage)
    }

    func releaseContents(showing image: CGImage, thumbnail: CGImage?) -> Bool {
        guard isSourceBacked, !released, let shown = contents, (shown as AnyObject) === image else { return false }
        endRequest()
        removeAnimation(forKey: "contents")
        contents = nil
        picture.release(showing: thumbnail)
        return true
    }

    func restoreContents() {
        guard released else { return }
        let fallback = picture.restore()
        guard let e = owner, let source, source.handles(e.style.image) else { contents = fallback; return }
        plainKey = nil
        picture.key = nil
        load(e, from: source, tint: sourceTint)
        guard contents == nil, let thumbnail = source.thumbnailImage(e.style.image, size: bounds.size, scale: contentsScale).map({ image in sourceTint.flatMap { ImageLayer.tinted(image, $0, grey: e.style.greyTint) } ?? (e.style.linearGray ? LoomLinearGray.image(image) : image) }) ?? fallback else { return }
        contents = thumbnail
        picture.fadesFromThumbnail = true
    }

    func reloadThemed(_ e: Element, theme: LoomTheme) {
        if let source, source.handles(e.style.image) { return }
        fixed = nil
        plainKey = nil
        picture.key = nil
        configure(e, theme: theme)
    }

    func endRequest() {
        generation += 1
        if request?.tracksViewportPriority == true { imageRenderer?.untrackImagePriority(self) }
        request?.cancel()
        request = nil
    }

    static func endRequests(under layer: CALayer) {
        if let image = layer as? ImageLayer { image.endRequest() }
        layer.sublayers?.forEach { endRequests(under: $0) }
    }

    static func gravity(_ mode: String) -> CALayerContentsGravity {
        if mode.hasPrefix("slice") || mode.hasPrefix("nine") || mode.hasPrefix("viewport") { return .resize }
        return ordinaryGravity(mode)
    }

    static func ordinaryGravity(_ mode: String) -> CALayerContentsGravity {
        switch mode {
        case "center": return .center
        case "fill", "aspectFill": return .resizeAspectFill
        case "stretch", "resize": return .resize
        default: return .resizeAspect
        }
    }

    static func clips(_ mode: String) -> Bool { LoomImageTransform.clips(mode) }

    static func options(_ e: Element) -> LoomImageOptions {
        let s = e.style
        let r = LoomCornerRadii(s.corners, fallback: s.cornerRadius) ?? LoomCornerRadii(.record([:]), fallback: s.cornerRadius)!
        return LoomImageOptions(contentMode: s.contentMode.isEmpty ? "fill" : s.contentMode, topLeft: r.topLeading, topRight: r.topTrailing, bottomLeft: r.bottomLeading, bottomRight: r.bottomTrailing, blur: s.blur)
    }

    static func renderKey(_ name: String, size: CGSize, color: UInt64, scale: CGFloat, style s: borrowing Style, font: FontSpec, theme: LoomTheme? = nil, symbolFallback: Bool = false, raster: Bool = false) -> RenderKey {
        let img = s.leafImage, symbol = LoomSymbolStyle.of(img.symbol, name: name), weight = isSymbolName(name) ? (symbol?.weight ?? font.weight) : nil
        return RenderKey(name: name, width: size.width, height: size.height, color: color, scale: scale, weight: weight == "regular" ? nil : weight,
                         imageScale: theme?.resolvedImageScale(fallback: scale) ?? 0, symbolsOnly: theme?.symbolsOnly ?? false, symbolSize: symbol?.size ?? 0,
                         symbolRaster: raster, symbolFallback: symbolFallback, hidesMissingSymbol: symbol.map { $0.fallback == nil } ?? false,
                         gray: theme != nil && img.linearGray, original: theme != nil && img.originalColors, greyTint: theme != nil && img.greyTint, icons: theme?.icons?.identity ?? 0)
    }

    private func load(_ e: Element, from source: LoomImageSource, tint: CGColor?) {
        let name = e.style.image, mode = e.style.contentMode, transforms = source.appliesTransforms(name)
        let size = bounds.size, scale = contentsScale
        let gravity: CALayerContentsGravity = transforms ? .resize : ImageLayer.ordinaryGravity(mode)
        if appliedGravity != gravity { contentsGravity = gravity }
        if !transforms, ImageLayer.clips(mode), !modelMasksToBounds { masksToBounds = true }
        let options = transforms ? ImageLayer.options(e) : LoomImageOptions()
        if transforms {
            if modelCornerRadius != 0 { cornerRadius = 0 }
            if filters != nil { filters = nil }
        }
        let space = sourceRasterSpace(e, source)
        let k = LoomSourceImageKey(name: name, width: size.width, height: size.height, scale: scale, options: transforms ? options : nil, space: space, tint: tint.map(ImageLayer.colorKey), gray: e.style.linearGray, greyTint: e.style.greyTint)
        guard k != sourceKey else { picture.postponed = nil; return }
        guard !postpones(k, from: source) else { return }
        let sameContent = contents != nil && sourceKey.map { source.contentIdentity($0.name) == source.contentIdentity(name) } == true
        let change = picture.change(to: k, hasPicture: contents != nil, sameContent: sameContent, crossfade: e.style.crossfadesHosted ? e.style.crossfade : nil)
        offersShown = change.offersPicture
        defer { offersShown = true }
        if isSourceBacked || plainKey != nil, change.endsFade { removeAnimation(forKey: "contents") }
        if plainKey != nil, animation(forKey: "opacity")?.value(forKey: Self.iconFadeKey) as? Bool == true {
            removeAnimation(forKey: "opacity")
        }
        reset(keepContents: change.keepsPicture)
        picture.start(change)
        sourceTint = tint
        guard size.width > 0, size.height > 0 else { contents = nil; return }
        let g = generation
        deliveredNow = false
        let deliver: (CGImage?, Bool) -> Void = { [weak self] image, animated in
            guard let self = self, self.generation == g, let animated = self.picture.accept(hasImage: image != nil, animated: animated) else { return }
            if image != nil, self.notedName != name {
                self.notedName = name
                self.imageRenderer?.noteShown(imageNamed: name)
            }
            let loading = LoomImageLoad.loading === self
            if loading {
                self.deliveredNow = true
                if LoomImageLoad.isOffered(image, by: self) { return }
            }
            let shade = k.gray && tint == nil ? image.map(LoomLinearGray.image) : image
            let drawn = space.flatMap { space in shade.map { LoomRasterSpace.drawn($0, space: space) } } ?? shade
            let image = tint.flatMap { tint in drawn.flatMap { ImageLayer.tinted($0, tint, grey: k.greyTint) } } ?? drawn
            guard !loading, LoomFrameCommit.queuesHostWork || LoomFrameCommit.waitsForFrame() else {
                self.applyLoaded(image, animated: animated)
                return
            }
            LoomFrameCommit.perform { [weak self] in
                guard let self = self, self.generation == g else { return }
                self.applyLoaded(image, animated: animated)
            }
        }
        request = LoomImageLoad.withLoading(self) {
            transforms ? source.loadImage(name, size: size, scale: scale, options: options, update: deliver) : source.loadImage(name, size: size, scale: scale, update: deliver)
        }
        if request?.tracksViewportPriority == true { imageRenderer?.trackImagePriority(self) }
        if !deliveredNow, change.clearsWhilePending, generation == g, contents != nil { contents = nil }
    }

    private func postpones(_ k: LoomSourceImageKey, from source: LoomImageSource) -> Bool {
        guard let renderer = imageRenderer, renderer.postponesImages else { return false }
        switch picture.turn(of: k, hasPicture: contents != nil) {
        case .loads: return false
        case .waits: break
        case .dependsOnHandoff:
            guard renderer.distantImagesResize else { return false }
        }
        if picture.wait(for: k) { renderer.postpone(self) }
        return true
    }

    override func layoutSublayers() {
        super.layoutSublayers()
        if let mask = mask as? LoomCaptureMask { mask.frame = bounds }
    }

    func applyLoaded(_ image: CGImage?, animated: Bool) {
        switch picture.arrive(image, animated: animated, holdsFirst: owner?.style.holdsFirst == true && contents != nil) {
        case .held: return
        case .cleared: removeAnimation(forKey: "contents")
        case let .shown(fade):
            if let renderer = imageRenderer, renderer.imagesReleased { (renderer.hostView as? LoomView)?.rearmImageRelease() }
            if let fade { crossfade(fade) }
        }
        contents = image
        if LoomShaders.live > 0 { LoomShaders.contentsChanged() }
    }

    static func image(for e: Element, size frame: CGSize, theme: LoomTheme, scale: CGFloat) -> CGImage? {
        e.withStyle { s in
            let img = s.leafImage, color = theme.color(e.effectiveForeground, default: "accent"), fallback = LoomSymbolStyle.fallback(img.symbol, name: s.image), name = fallback ?? s.image, font = e.effectiveFont
            let raster = fallback == nil ? LoomSymbolStyle.rasterSize(s, font: font, mode: img.mode, scale: scale) : nil, size = raster ?? frame
            let k = renderKey(name, size: size, color: colorKey(color), scale: scale, style: s, font: font, theme: theme, symbolFallback: fallback != nil, raster: raster != nil)
            guard let tint = ownTint(s, theme: theme) else { return untinted(name, key: k, color: color, size: size, theme: theme, scale: scale) }
            var tintedKey = k; tintedKey.tint = colorKey(tint)
            if let c = cache.get(tintedKey) { return c }
            if let direct = directlyTinted(name, key: k, tint: tint, size: size, scale: scale, theme: theme) { cache.set(tintedKey, direct); return direct }
            let image = untinted(name, key: k, color: color, size: size, theme: theme, scale: scale).flatMap { tinted($0, tint, grey: k.greyTint) }
            if image != nil { cache.set(tintedKey, image) }
            return image
        }
    }

    private static func untinted(_ name: String, key k: RenderKey, color: CGColor, size: CGSize, theme: LoomTheme, scale: CGFloat) -> CGImage? {
        if let c = cache.get(k) { return c }
        if let themed = theme.images?(name) {
            let shaped = k.symbolFallback ? tinted(themed, color) ?? themed : themed
            let image = k.gray ? LoomLinearGray.image(shaped) : shaped
            cache.set(k, image)
            return image
        }
        if !theme.symbolsOnly && LoomImageNames.isWatched(name) {
            cache.set(k, nil)
            return nil
        }
        let resolved = resolve(name, size: size, color: color, scale: scale, weight: k.weight, symbolSize: k.symbolSize, symbolRaster: k.symbolRaster, symbolsOnly: theme.symbolsOnly, hidesMissingSymbol: k.hidesMissingSymbol, original: k.original, icons: theme.icons)
        let image = k.gray ? resolved.image.map(LoomLinearGray.image) : resolved.image
        if resolved.found { cache.set(k, image) }
        return image
    }

    static func directlyTinted(_ name: String, key k: RenderKey, tint: CGColor, size: CGSize, scale: CGFloat, theme: LoomTheme) -> CGImage? {
        guard k.symbolSize > 0, !k.symbolFallback, LoomSymbolStyle.isAvailable(name), !LoomImageNames.isWatched(name), theme.icons?.contains(name) != true, theme.images?(name) == nil else { return nil }
        return resolve(name, size: size, color: tint, scale: scale, weight: k.weight, symbolSize: k.symbolSize, symbolRaster: k.symbolRaster, symbolsOnly: theme.symbolsOnly, hidesMissingSymbol: k.hidesMissingSymbol, icons: theme.icons).image
    }

    static func ownTint(_ e: Element, theme: LoomTheme) -> CGColor? { e.withStyle { ownTint($0, theme: theme) } }
    static func ownTint(_ s: borrowing Style, theme: LoomTheme) -> CGColor? { s.tint.flatMap(theme.colorOrNil) }

    static func resolvePlain(_ s: borrowing Style, font: FontSpec, foreground: ColorRef?, name: String, symbolFallback: String?, size: CGSize, scale: CGFloat, theme: LoomTheme, space: CGColorSpace?, tint: CGColor?, existing: RenderKey? = nil) -> (image: CGImage?, key: RenderKey, tint: UInt64?, center: CGRect, themed: Bool)? {
        let mode = s.leafImage.mode, color = theme.color(foreground, default: "accent"), colorKey = colorKey(color), tintKey = tint.map(ImageLayer.colorKey)
        let imageScale = theme.resolvedImageScale(fallback: scale)
        let raster = symbolFallback == nil ? LoomSymbolStyle.rasterSize(s, font: font, mode: mode, scale: scale) : nil
        let target = raster ?? (size == .zero ? CGSize(width: 20, height: 20) : size)
        var base = renderKey(name, size: target, color: colorKey, scale: scale, style: s, font: font, theme: theme, symbolFallback: symbolFallback != nil, raster: raster != nil)
        base.space = space
        if mode.hasPrefix("slice") || mode.hasPrefix("nine") { base.mode = mode }
        var k = base; k.tint = tintKey
        guard k != existing else { return nil }
        let image: CGImage?
        if let cached = cache.get(k) {
            image = cached
        } else if let tint, let direct = directlyTinted(name, key: k, tint: tint, size: target, scale: scale, theme: theme) {
            image = space.map { LoomRasterSpace.drawn(direct, space: $0) } ?? direct
            cache.set(k, image)
        } else {
            let plain: CGImage?; var found = true
            if tintKey != nil, let c = cache.get(base) {
                plain = c
            } else {
                let themed = theme.images?(name).map { symbolFallback == nil ? $0 : tinted($0, color) ?? $0 }
                noteThemed(name, themed != nil)
                let resolved: (image: CGImage?, found: Bool) = themed.map { ($0, true) } ?? (!theme.symbolsOnly && LoomImageNames.isWatched(name) ? (nil, true) : (placeholders.get(base).map { ($0, false) } ?? resolve(name, size: target, color: color, scale: scale, weight: k.weight, symbolSize: k.symbolSize, symbolRaster: k.symbolRaster, symbolsOnly: theme.symbolsOnly, hidesMissingSymbol: k.hidesMissingSymbol, original: k.original, icons: theme.icons)))
                plain = resolved.image.map { k.gray ? LoomLinearGray.image($0) : $0 }.map { img in space.map { LoomRasterSpace.drawn(img, space: $0) } ?? img }.map { img in LoomImageTransform.nine(mode).flatMap { nine(img, insets: $0, size: target, scale: scale) } ?? img }
                found = resolved.found
                if found { cache.set(base, plain) } else { placeholders.set(base, resolved.image) }
            }
            image = tint.flatMap { t in plain.flatMap { tinted($0, t, grey: k.greyTint) } } ?? plain
            if tint != nil, found { cache.set(k, image) }
        }
        let center = LoomImageTransform.slice(mode).flatMap { insets in image.map { LoomImageTransform.contentsCenter(insets, imageSize: CGSize(width: CGFloat($0.width) / imageScale, height: CGFloat($0.height) / imageScale)) } } ?? fullCenter
        return (image, k, tintKey, center, image != nil && symbolFallback == nil && LoomImageTransform.nine(mode) == nil && themedNames[name] == true)
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        if e.style.image.hasPrefix(LoomFlights.ghostPrefix) {
            plainKey = nil
            fixed = nil
            contentsGravity = ImageLayer.gravity(e.style.contentMode)
            if ImageLayer.clips(e.style.contentMode), !masksToBounds { masksToBounds = true }
            contents = LoomFlights.ghost(named: e.style.image)
            return
        }
        if let source = source, source.handles(e.style.image) {
            load(e, from: source, tint: ImageLayer.ownTint(e, theme: theme))
            if !e.style.holdsFirst, let held = picture.letGo() { applyLoaded(held.image, animated: false) }
            return
        }
        if isSourceBacked || request != nil {
            removeAnimation(forKey: "contents")
            reset()
        }
        let mode = e.style.contentMode, gravity = ImageLayer.gravity(mode)
        if appliedGravity != gravity { contentsGravity = gravity }
        if ImageLayer.clips(mode), !masksToBounds { masksToBounds = true }
        let requested = e.style.image, symbolFallback = LoomSymbolStyle.fallback(e, name: requested), name = symbolFallback ?? requested
        if !theme.symbolsOnly, !LoomImageNames.watched.isEmpty, LoomImageNames.watched[name] != nil { LoomImageNames.note(self, name: name, theme: theme) }
        guard !name.isEmpty else {
            if plainKey != nil, contents != nil, e.style.crossfade > 0 { crossfade(e.style.crossfade) }
            plainKey = RenderKey(name: "", width: 0, height: 0, color: 0, scale: 0, weight: nil)
            fixed = nil
            contents = nil
            return
        }
        let scale = contentsScale, space: CGColorSpace? = rasterSpace !== LoomRasterSpace.sRGB && LoomRasterSpace.inRowGroup(e) ? rasterSpace : nil
        let tint = ImageLayer.ownTint(e, theme: theme), tintKey = tint.map(ImageLayer.colorKey)
        let colorKey = ImageLayer.colorKey(theme.color(e.effectiveForeground, default: "accent")), imageScale = theme.resolvedImageScale(fallback: scale), icons = theme.icons?.identity ?? 0
        if symbolFallback == nil, let f = fixed, contents != nil, plainKey?.name == name, f.mode == mode, f.color == colorKey, f.scale == scale, f.imageScale == imageScale, f.space === space, f.tint == tintKey, f.gray == e.style.linearGray, f.greyTint == e.style.greyTint, f.icons == icons { return }
        fixed = nil
        guard let resolved = e.withStyle({ ImageLayer.resolvePlain($0, font: e.effectiveFont, foreground: e.effectiveForeground, name: name, symbolFallback: symbolFallback, size: bounds.size, scale: scale, theme: theme, space: space, tint: tint, existing: plainKey) }) else { return }
        let changed = plainKey != nil && (plainKey?.name != name || shownTint != tintKey), hadImage = contents != nil
        shownTint = tintKey
        plainKey = resolved.key
        if changed, e.style.crossfade > 0, resolved.image != nil, imageRenderer?.rescaling != true {
            if hadImage { crossfade(e.style.crossfade) } else { fadeIn(e.style.crossfade) }
        }
        contents = resolved.image
        if resolved.themed { fixed = Fixed(mode: mode, color: colorKey, scale: scale, imageScale: imageScale, space: space, tint: tintKey, gray: e.style.linearGray, greyTint: e.style.greyTint, icons: icons) }
        if contentsCenter != resolved.center { contentsCenter = resolved.center }
    }

    private static func inRGB(_ image: CGImage) -> CGImage? {
        guard let space = image.colorSpace, space.model != .rgb else { return image }
        guard let ctx = LoomRasterSpace.context(width: image.width, height: image.height) else { return nil }
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        return ctx.makeImage()
    }

    static func tinted(_ original: CGImage, _ color: CGColor, grey: Bool = false, space: CGColorSpace? = nil) -> CGImage? {
        guard let image = grey ? inRGB(original) : original else { return nil }
        guard let ctx = LoomRasterSpace.context(width: image.width, height: image.height, space: space ?? image.colorSpace ?? LoomRasterSpace.sRGB) else { return nil }
        let r = CGRect(x: 0, y: 0, width: image.width, height: image.height)
        ctx.clip(to: r, mask: image)
        ctx.setFillColor(color)
        ctx.fill(r)
        return ctx.makeImage()
    }

    private func crossfade(_ duration: Double) {
        let a = CABasicAnimation(keyPath: "contents")
        a.duration = duration
        add(a, forKey: "contents")
    }

    private func fadeIn(_ duration: Double) {
        let a = CABasicAnimation(keyPath: "opacity")
        a.setValue(true, forKey: Self.iconFadeKey)
        a.fromValue = NSNumber(value: Float(0))
        a.toValue = NSNumber(value: opacity)
        a.duration = duration
        a.timingFunction = CAMediaTimingFunction(name: .easeOut)
        add(a, forKey: "opacity")
    }

    static func nine(_ image: CGImage, insets: NSEdgeInsets, size: CGSize, scale: CGFloat) -> CGImage? {
        guard let (pw, ph) = LoomRuntimeLimits.bitmap(width: size.width, height: size.height, scale: scale, rounding: .towardZero), let bitmap = LoomBitmap(width: pw, height: ph, space: LoomRasterSpace.sRGB) else { return nil }
        let ctx = bitmap.context
        ctx.scaleBy(x: scale, y: scale)
        ctx.interpolationQuality = .high
        LoomImageTransform.drawSlice(image, in: ctx, bounds: CGRect(origin: .zero, size: size), insets: insets, scale: scale)
        return bitmap.makeImage()
    }

    static func isSymbolName(_ name: String) -> Bool {
        !name.isEmpty && name.utf8.allSatisfy { ($0 >= 97 && $0 <= 122) || ($0 >= 48 && $0 <= 57) || $0 == 46 }
    }

    static func checkboxImage(_ name: String, _ style: borrowing Style, _ font: FontSpec, _ foreground: ColorRef?, size: CGSize, theme: LoomTheme, scale: CGFloat) -> (CGImage?, CGFloat) {
        guard !name.isEmpty else { return (nil, scale) }
        if let image = theme.images?(name) { return (image, theme.resolvedImageScale(fallback: scale)) }
        let color = theme.color(foreground, default: "accent"), size = LoomCheckboxControl.imageSize(size)
        let key = renderKey(name, size: size, color: colorKey(color), scale: scale, style: style, font: font)
        if let cached = cache.get(key) { return (cached, scale) }
        let image = render(name, size: size, color: color, scale: scale, weight: key.weight, symbolSize: key.symbolSize, hidesMissingSymbol: key.hidesMissingSymbol)
        cache.set(key, image)
        return (image, scale)
    }

    static func render(_ name: String, size: CGSize, color: CGColor, scale: CGFloat, weight: String?, symbolSize: CGFloat = 0, symbolsOnly: Bool = false, hidesMissingSymbol: Bool = false) -> CGImage? {
        resolve(name, size: size, color: color, scale: scale, weight: weight, symbolSize: symbolSize, symbolsOnly: symbolsOnly, hidesMissingSymbol: hidesMissingSymbol).image
    }

    static func resolve(_ name: String, size: CGSize, color: CGColor, scale: CGFloat, weight: String?, symbolSize: CGFloat = 0, symbolRaster: Bool = false, symbolsOnly: Bool = false, hidesMissingSymbol: Bool = false, original: Bool = false, icons: LoomIconSet? = nil) -> (image: CGImage?, found: Bool) {
        guard let (pw, ph) = LoomRuntimeLimits.bitmap(width: size.width, height: size.height, scale: scale, rounding: .towardZero),
              !symbolsOnly || pw * ph <= 512 * 512 else { return (nil, true) }
        let scheme = name.utf8.contains(58)
        var image: LoomImage? = symbolsOnly || scheme ? nil : icons?.image(named: name)
        if image == nil, #available(macOS 11.0, *), !scheme, isSymbolName(name) {
            image = LoomImage(symbol: name, size: symbolSize > 0 ? symbolSize : min(size.width, size.height) * 0.8, weight: LoomTheme.weight(weight ?? "regular"))
        }
        if symbolsOnly && image == nil { return (nil, true) }
        let symbol = image != nil
        if image == nil, !scheme, LoomRuntimeLimits.isPlainImageName(name) { image = LoomImageNames.named(name) }
        if image == nil, hidesMissingSymbol { return (nil, false) }
        guard let bitmap = LoomBitmap(width: pw, height: ph, space: LoomRasterSpace.sRGB) else { return (nil, true) }
        let ctx = bitmap.context
        let pixels = symbolRaster && image != nil
        if !pixels { ctx.scaleBy(x: scale, y: scale) }
        let canvas = pixels ? CGRect(x: 0, y: 0, width: pw, height: ph) : CGRect(origin: .zero, size: size)
        if let img = image {
            let r = pixels ? canvas : LoomSymbolStyle.drawRect(natural: img.size, in: size, shrinkOnly: symbolSize > 0)
            img.draw(in: r, of: ctx)
            if !original || symbol {
                ctx.setBlendMode(.sourceIn)
                ctx.setFillColor(color)
                ctx.fill(canvas)
            }
        } else {
            ctx.setFillColor(color)
            ctx.fillEllipse(in: CGRect(origin: .zero, size: size).insetBy(dx: size.width * 0.2, dy: size.height * 0.2))
        }
        return (bitmap.makeImage(), image != nil)
    }
}

final class ScrollLayer: LoomLayer {
    let content = CALayer()
    let indicator = CALayer()
    var horizontal = false
    var showsIndicator = true {
        didSet {
            guard !showsIndicator, oldValue else { return }
            hideIndicator()
        }
    }
    static func holding(_ content: CALayer) -> ScrollLayer? {
        let scroll = content.superlayer as? ScrollLayer
        return scroll?.content === content ? scroll : nil
    }

    typealias Knob = (frame: CGRect, radius: CGFloat)
    private(set) var knobs: (resting: Knob, expanded: Knob)?

    override func commonInit() {
        super.commonInit()
        masksToBounds = true
        content.anchorPoint = .zero
        content.actions = ["position": NSNull(), "bounds": NSNull(), "sublayers": NSNull()]
        indicator.actions = ["position": NSNull(), "bounds": NSNull(), "opacity": NSNull()]
        indicator.cornerRadius = 1.5
        indicator.opacity = 0
        addSublayer(content)
        addSublayer(indicator)
    }

    override func configure(_ e: Element, theme: LoomTheme) {
        let style = LoomScrollIndicator.style
        indicator.backgroundColor = LoomScrollIndicator.color(dark: theme.isDark, style: style) ?? LoomTheme.faded(theme.color(nil, default: "secondary"), to: 0.6)
    }

    func placeIndicator(_ knobs: (resting: Knob, expanded: Knob)?) {
        self.knobs = knobs
        guard !horizontal, showsIndicator, let knobs else {
            dropIndicatorFlash()
            if !showsIndicator { hideIndicator() }
            return
        }
        let knob = indicatorExpanded ? knobs.expanded : knobs.resting
        if indicator.frame != knob.frame { indicator.frame = knob.frame }
        if indicator.cornerRadius != knob.radius { indicator.cornerRadius = knob.radius }
    }

    private(set) var indicatorExpanded = false

    func setIndicatorExpanded(_ expanded: Bool) {
        guard indicatorExpanded != expanded else { return }
        indicatorExpanded = expanded
        let knob = expanded ? knobs?.expanded : knobs?.resting
        let target = knob?.frame ?? .zero
        let from = indicator.presentation()?.frame ?? indicator.frame
        indicator.frame = target
        indicator.cornerRadius = knob?.radius ?? 0
        if target != .zero, from != .zero, from != target {
            let bounds = CABasicAnimation(keyPath: "bounds")
            bounds.fromValue = NSValue(rect: CGRect(origin: .zero, size: from.size))
            let position = CABasicAnimation(keyPath: "position")
            position.fromValue = NSValue(point: CGPoint(x: from.midX, y: from.midY))
            let radius = CABasicAnimation(keyPath: "cornerRadius")
            radius.fromValue = from.width / 2
            for a in [bounds, position, radius] {
                a.duration = 0.15
                a.timingFunction = CAMediaTimingFunction(name: .easeOut)
                indicator.add(a, forKey: "expand." + (a.keyPath ?? ""))
            }
        }
        if expanded { showIndicator() } else { flashIndicator() }
    }

    func showIndicator() {
        guard indicatorScrollable else { return }
        indicatorHideAt = .infinity
        stopIndicatorFade()
        if indicator.opacity != 1 { indicator.opacity = 1 }
    }


    var indicatorScrollable: Bool { !horizontal && showsIndicator && knobs != nil }

    static var indicatorClock: () -> CFTimeInterval = CACurrentMediaTime
    static var scheduleIndicatorWork: (CFTimeInterval, @escaping () -> Void) -> Void = { delay, work in
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: work)
    }

    private var indicatorHideAt: CFTimeInterval = 0
    private var indicatorFadeScheduled = false
    private var indicatorFading = false

    func flashIndicator() {
        guard indicatorScrollable else { return }
        let hold = LoomScrollIndicator.holdTime(style: LoomScrollIndicator.style)
        indicatorHideAt = ScrollLayer.indicatorClock() + hold
        stopIndicatorFade()
        if indicator.opacity != 1 { indicator.opacity = 1 }
        if !indicatorFadeScheduled { scheduleIndicatorFade(after: hold) }
    }

    private func hideIndicator() {
        indicatorHideAt = 0
        stopIndicatorFade()
        if indicator.opacity != 0 { indicator.opacity = 0 }
    }

    private func dropIndicatorFlash() {
        guard indicatorHideAt.isFinite else { return }
        indicatorHideAt = 0
        stopIndicatorFade()
        if indicator.opacity != 0 { indicator.opacity = 0 }
    }

    private func stopIndicatorFade() {
        guard indicatorFading else { return }
        indicatorFading = false
        indicator.removeAnimation(forKey: "flash")
    }

    private func scheduleIndicatorFade(after delay: CFTimeInterval) {
        indicatorFadeScheduled = true
        ScrollLayer.scheduleIndicatorWork(delay) { [weak self] in
            guard let self else { return }
            self.indicatorFadeScheduled = false
            self.fadeIndicatorIfDue()
        }
    }

    private func fadeIndicatorIfDue() {
        guard indicatorHideAt.isFinite, indicatorHideAt > 0 else { return }
        let left = indicatorHideAt - ScrollLayer.indicatorClock()
        if left > 0.002 {
            scheduleIndicatorFade(after: left)
            return
        }
        indicatorHideAt = 0
        guard indicator.opacity != 0 else { return }
        let fade = { [weak self] () -> Void in self?.fadeIndicator() }
        if !LoomFrameCommit.inNextFrame(fade) { fade() }
    }

    private func fadeIndicator() {
        guard indicatorHideAt == 0, indicator.opacity != 0 else { return }
        indicator.opacity = 0
        let fade = CABasicAnimation("opacity", from: 1, to: 0, seconds: LoomScrollIndicator.fadeTime(style: LoomScrollIndicator.style))
        indicator.add(fade, forKey: "flash")
        indicatorFading = true
    }
}

final class LetterLayer: LoomActionlessCALayer {}

final class LoomBakedGlassLayer: LoomActionlessCALayer {}

open class SimpleLayer: CALayer {
    public var didExitHierarchy: (() -> Void)?
    public var isInHierarchy: Bool = false {
        didSet {
            if !isInHierarchy { didExitHierarchy?() }
        }
    }

    override open func action(forKey event: String) -> CAAction? {
        if event == kCAOnOrderIn {
            isInHierarchy = true
        } else if event == kCAOnOrderOut {
            isInHierarchy = false
        }
        return NSNull()
    }

    override public init() {
        super.init()
        contentsScale = System.backingScale
    }

    public init(frame frameRect: NSRect) {
        super.init()
        contentsScale = System.backingScale
        frame = frameRect
    }

    override public init(layer: Any) {
        super.init(layer: layer)
    }

    required public convenience init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

public final class LoomLayerHostRootLayer: CALayer {
    weak var host: LoomLayerHost?
    fileprivate var foreground: CALayer?

    public override func layoutSublayers() {
        super.layoutSublayers()
        host?.rootLayerDidLayout()
    }
}

extension LoomLayerHost {
    public var foreground: CALayer {
        if let plane = layer.foreground { return plane }
        let plane = LoomPlaneLayer.make()
        plane.anchorPoint = .zero
        layer.foreground = plane
        renderer.raisedHost = { [weak plane] in plane }
        rebuild()
        return plane
    }
}

extension CATransition {
    convenience init(_ transition: LoomContentTransition) {
        self.init()
        duration = transition.duration
        if transition.easesOut { timingFunction = CAMediaTimingFunction(name: .easeOut) }
        switch transition.move {
        case .fade: type = .fade
        case let .push(edge): (type, subtype) = (.push, edge.subtype)
        case let .moveIn(edge): (type, subtype) = (.moveIn, edge.subtype)
        }
    }
}

private extension LoomSwapMove.Edge {
    var subtype: CATransitionSubtype {
        switch self {
        case .left: return .fromLeft
        case .right: return .fromRight
        case .top: return .fromBottom
        case .bottom: return .fromTop
        }
    }
}

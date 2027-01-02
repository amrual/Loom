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

final class LoomLayer: CALayer {
    private(set) var modelShadowOpacity: Float = 0
    override var shadowOpacity: Float {
        get { super.shadowOpacity }
        set {
            super.shadowOpacity = newValue
            modelShadowOpacity = newValue
        }
    }

    private final var ownerLink: ElementLink?
    final var owner: Element? {
        get { ownerLink?.element }
        set { ownerLink = newValue?.link }
    }
    final var surface: LoomSurface?
    final var inactivePauseMark: UInt32 = 0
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

    func cached(_ box: TextBox, color: CGColor, size: CGSize, scale: CGFloat, inset: Insets, align: Align, space: CGColorSpace) -> CGImage? {
        guard box.rasterized else { return nil }
        return hit(TextRasterizer.key(box, color, size, scale, inset, align, space), box: box)
    }

    func hit(_ key: Key, box: TextBox) -> CGImage? {
        if let host = box.key.host as? RegisteredHostTextIdentity {
            guard let raster = host.raster, raster.key == key else { return nil }
            return raster.image
        }
        guard box.rasterized, let hit = cache.get(key, owner: box.rasterOwner) else { return nil }
        return hit
    }

    func draw(_ plan: Plan, box: TextBox, color: CGColor, scale: CGFloat, async: Bool, streamed: StreamedText? = nil, banded: Bool = false, store: Bool = true, direct: Bool = false, completion: @escaping (Drawing?) -> Void) {
        rendered += 1
        let drawing = (banded ? streamed?.drawBands(box, plan) : nil).map(Drawing.bands)
            ?? TextRasterizer.raster(plan, box: box, color: color, scale: scale, streamed: streamed, direct: direct).map(Drawing.image)
        if store { keep(drawing, plan.key, box: box) }
        completion(drawing)
    }
}

protocol LoomTextLayerHost: LoomEffectHost {
    var images: LoomImageSource? { get }
    var emojiLayers: NSHashTable<LoomInlineEmoji> { get }
    var inlineMediaLayers: NSHashTable<LoomInlineEmoji> { get }
    var dustFrozen: Bool { get }
    func inlineMediaAdded()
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

enum TextLayer {
    static let outset = LoomTextOutset.standard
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
}

final class LiveTextLayer: CALayer {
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

    func clear() {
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
            if box.key.host == nil, let image = raster.draw() { contents = image; return }
        }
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

enum ImageLayer {
    static let placeholderName = "loom.imagePlaceholder"
    static let fullCenter = CGRect(x: 0, y: 0, width: 1, height: 1)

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

    static var themedNames: [String: Bool] = [:]

    static func noteThemed(_ name: String, _ themed: Bool) {
        if themedNames.count >= 1024 { themedNames.removeAll(keepingCapacity: true) }
        themedNames[name] = themed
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

    static func renderKey(_ name: String, size: CGSize, color: UInt64, scale: CGFloat, style s: borrowing Style, font: FontSpec, theme: LoomTheme? = nil, symbolFallback: Bool = false, raster: Bool = false) -> RenderKey {
        let img = s.leafImage, symbol = LoomSymbolStyle.of(img.symbol, name: name), weight = isSymbolName(name) ? (symbol?.weight ?? font.weight) : nil
        return RenderKey(name: name, width: size.width, height: size.height, color: color, scale: scale, weight: weight == "regular" ? nil : weight,
                         imageScale: theme?.resolvedImageScale(fallback: scale) ?? 0, symbolsOnly: theme?.symbolsOnly ?? false, symbolSize: symbol?.size ?? 0,
                         symbolRaster: raster, symbolFallback: symbolFallback, hidesMissingSymbol: symbol.map { $0.fallback == nil } ?? false,
                         gray: theme != nil && img.linearGray, original: theme != nil && img.originalColors, greyTint: theme != nil && img.greyTint, icons: theme?.icons?.identity ?? 0)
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
        let color = theme.color(foreground, default: "accent"), size = size == .zero ? CGSize(width: 20, height: 20) : size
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

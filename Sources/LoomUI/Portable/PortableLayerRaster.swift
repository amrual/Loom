#if LOOM_PORTABLE
import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomGeometry
import LoomNavigation

extension LoomPictureRect {
    var rect: CGRect { CGRect(x: x, y: y, width: width, height: height) }

    init(_ keys: LoomLayerKeyframes?) {
        let pose = keys?.pose ?? LoomLayerKeyframes.Pose()
        self.init(x: pose.offset.x, y: pose.offset.y, width: pose.scale.width, height: pose.scale.height)
    }

    init(_ rect: CGRect) {
        self.init(x: Double(rect.minX), y: Double(rect.minY), width: Double(rect.width), height: Double(rect.height))
    }
}

extension LoomPictureTransform {
    init(_ transform: LoomTransform) {
        self.init(a: Double(transform.a), b: Double(transform.b), c: Double(transform.c), d: Double(transform.d),
                  tx: Double(transform.tx), ty: Double(transform.ty))
    }
}

extension LoomPicturePixel {
    init(_ pixel: SIMD4<Float>) {
        self.init(blue: pixel.x, green: pixel.y, red: pixel.z, alpha: pixel.w)
    }
}

extension LoomShapePath {
    var layerElements: [Double] {
        var numbers: [Double] = []
        numbers.reserveCapacity(elements.count * 3)
        func point(_ p: CGPoint) {
            numbers.append(Double(p.x))
            numbers.append(Double(p.y))
        }
        for element in elements {
            switch element {
            case let .move(p): numbers.append(0); point(p)
            case let .line(p): numbers.append(1); point(p)
            case let .curve(a, b, c): numbers.append(2); point(a); point(b); point(c)
            case .close: numbers.append(3)
            }
        }
        return numbers
    }
}

struct LoomLayerCanvas {
    typealias Pixel = SIMD4<Float>

    let left: Int
    let top: Int
    let width: Int
    let height: Int
    private(set) var layer: LoomBridgeObject

    init?(fitting area: CGRect, scale: inout CGFloat) {
        let fit = loom_picture_layer_fit(LoomPictureRect(area), scale)
        self.init(fit.layer, fit.frame.rect)
        scale = fit.scale
    }

    init?(covering device: CGRect) {
        let box = device.integral
        self.init(loom_picture_layer_open(LoomPictureRect(box)), box)
    }

    private init?(_ answer: LoomBridgeAnswer, _ box: CGRect) {
        guard let opened = try? LoomBridgeObject(answer) else { return nil }
        (left, top, width, height) = (Int(box.minX), Int(box.minY), Int(box.width), Int(box.height))
        layer = opened
    }

    var frame: CGRect { CGRect(x: left, y: top, width: width, height: height) }

    func covered(_ device: CGRect) -> (columns: Range<Int>, rows: Range<Int>) {
        let shared = device.intersection(frame)
        guard !shared.isNull, shared.width > 0, shared.height > 0 else { return (0 ..< 0, 0 ..< 0) }
        let box = shared.integral
        return (Int(box.minX) ..< min(left + width, Int(box.maxX)), Int(box.minY) ..< min(top + height, Int(box.maxY)))
    }

    mutating func edit(_ body: (UInt64) -> Bool) {
        if !isKnownUniquelyReferenced(&layer) {
            guard let copy = try? LoomBridgeObject(layer.use(loom_picture_layer_copy)) else { return }
            layer = copy
        }
        _ = layer.use(body)
    }

    mutating func draw(_ picture: LoomPixelImage, _ body: (UInt64, LoomPictureRows, [UInt8]) -> Bool) {
        guard let grid = LoomPixelGrid(picture) else { return }
        let rows = LoomPictureRows(width: grid.width, height: grid.height, stride: grid.bytesPerRow)
        edit { body($0, rows, grid.pixels) }
    }

    private func bytes() -> [UInt8]? {
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        guard layer.use({ loom_picture_layer_read($0, &bytes, bytes.count) }) == LOOM_BRIDGE_DONE else { return nil }
        return bytes
    }

    func image() -> LoomPixelImage? {
        guard let bytes = bytes() else { return nil }
        return LoomBitmap.image(bytes, width: width, height: height, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
    }
}

final class LoomLayerRaster {
    typealias Pixel = LoomLayerCanvas.Pixel

    static func channels(_ color: LoomColor) -> (red: CGFloat, green: CGFloat, blue: CGFloat, alpha: CGFloat) {
        let parts = color.components ?? []
        if parts.count >= 4 { return (parts[0], parts[1], parts[2], parts[3]) }
        if parts.count == 2 { return (parts[0], parts[0], parts[0], parts[1]) }
        return (0, 0, 0, 0)
    }

    static func premultiplied(_ color: LoomColor?) -> Pixel {
        guard let color else { return .zero }
        let parts = channels(color), alpha = Float(parts.alpha)
        return Pixel(Float(parts.blue) * alpha, Float(parts.green) * alpha, Float(parts.red) * alpha, alpha)
    }

    private static let lock = NSLock()
    private static var hosts: [UInt64: LoomLayerRaster] = [:]
    private static let read: LoomPictureHostRead = { host, index, measuring in
        LoomLayerRaster.lock.withLock { LoomLayerRaster.hosts[host] }?.node(index, measuring: measuring) ?? LoomPictureHostLayer()
    }
    private static let paint: LoomPictureHostDraw = { host, index, request in
        LoomLayerRaster.lock.withLock { LoomLayerRaster.hosts[host] }?.paint(index, request)
    }
    private var layers: [SimpleLayer] = []
    private var canvas: LoomLayerCanvas!
    private var capture = false

    private func use<T>(_ root: SimpleLayer, _ work: (UInt64) -> T) -> T {
        let id = UInt64(UInt(bitPattern: ObjectIdentifier(self)))
        layers.append(root)
        Self.lock.withLock { Self.hosts[id] = self }
        defer {
            Self.lock.withLock { Self.hosts[id] = nil }
            layers.removeAll(keepingCapacity: true)
        }
        return work(id)
    }

    private func node(_ index: Int, measuring: Bool) -> LoomPictureHostLayer {
        let layer = layers[index], scroll = layer.playedScroll ?? .zero
        var n = LoomPictureHostLayer()
        n.hidden = layer.isHidden
        n.protectedContent = layer.isHeldFromCapture
        n.frame = LoomPictureRect(layer.runFrame)
        n.anchorX = layer.anchorPoint.x
        n.anchorY = layer.anchorPoint.y
        n.transform = LoomPictureTransform(layer.placedTransform)
        n.played = LoomPictureRect(layer.keyframes)
        let slide = layer.slid ?? .zero
        n.slideX = slide.x
        n.slideY = slide.y
        n.scrollX = scroll.x
        n.scrollY = scroll.y
        n.clips = layer.masksToBounds
        n.width = layer.shownBorderWidth
        n.gradient = layer is LoomGradientLayer
        if let color = layer.shownBackground {
            n.hasFill = true
            if !measuring { n.fill = LoomPicturePixel(Self.premultiplied(color)) }
        }
        if !measuring {
            n.opacity = layer.shownOpacity
            n.radius = layer.shownCornerRadius
            n.corners = UInt32(layer.maskedCorners.rawValue & 15)
            n.hard = layer.edgeAntialiasingMask.isEmpty
            if let color = layer.shownBorderColor {
                n.hasBorder = true
                n.border = LoomPicturePixel(Self.premultiplied(color))
            }
        }
        if let frame = layer.pictureFrame {
            n.hasPicture = true
            n.picture = LoomPictureRect(frame)
        }
        if let look = (layer as? LoomShapeLayer)?.look {
            n.hasPath = true
            if measuring { n.path = LoomPictureRect(Self.area(look).offsetBy(dx: scroll.x, dy: scroll.y)) }
        }
        if let host = (layer as? LoomLayerHostRootLayer)?.host {
            n.hasPage = true
            n.page = LoomPictureRect(CGRect(origin: scroll, size: host.view.frame.size))
        }
        if let old = layer.runs?.pose.transition {
            n.hasPrevious = true
            n.previous = LoomPictureRect(old.frame)
            n.part = old.part
        }
        n.first = layers.count
        if let children = layer.sublayers {
            layers.append(contentsOf: measuring ? children : layer.paintedSublayers)
            n.count = children.count
        }
        if let mask = layer.mask {
            n.mask = layers.count
            layers.append(mask)
        }
        return n
    }

    private func paint(_ index: Int, _ p: LoomPictureHostPaint) {
        let layer = layers[index], t = p.transform
        let transform = LoomTransform(a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty)
        let frame = p.frame.rect
        switch Int(p.kind) {
        case LOOM_HOST_GRADIENT:
            if let gradient = layer as? LoomGradientLayer { Self.draw(gradient.look, round: p.clip, into: &canvas, transform) }
        case LOOM_HOST_PATH:
            if let look = (layer as? LoomShapeLayer)?.look { Self.draw(look, into: &canvas, transform) }
        case LOOM_HOST_PAGE:
            guard let view = (layer as? LoomLayerHostRootLayer)?.host?.view, let image = capture ? view.capture(scale: p.scale) : view.nextPicture(scale: p.scale) else { return }
            Self.draw(image, in: frame, into: &canvas, transform, nearest: false, tint: nil, clip: nil)
        case LOOM_HOST_PICTURE:
            guard let image = layer.picture else { return }
            Self.draw(image, in: frame, into: &canvas, transform, nearest: layer.filter(for: image, across: p.scale) == .nearest, tint: layer.contentsTint, clip: p.clipped ? p.clip : nil)
        case LOOM_HOST_PREVIOUS:
            if let image = layer.runs?.pose.transition?.image { Self.draw(image, in: frame, into: &canvas, transform, nearest: false, tint: nil, clip: nil) }
        default: break
        }
    }

    private static func area(_ look: LoomShapeLayer.Look) -> CGRect {
        let reach = (look.stroke == nil ? 0 : look.lineWidth) / 2 * max(1, look.join == .miter ? look.miterLimit : 1.5)
        return look.path.boundingBoxOfPath.insetBy(dx: -reach, dy: -reach)
    }

    fileprivate static func measure(_ layer: SimpleLayer, scale: CGFloat, visible: CGRect?) -> LoomPictureHostArea {
        LoomLayerRaster().use(layer) { loom_picture_host_area($0, read, visible == nil, LoomPictureRect(visible ?? .zero), scale) }
    }

    static func area(_ layer: SimpleLayer, scale: CGFloat, visible: CGRect) -> CGRect {
        let result = measure(layer, scale: scale, visible: visible).frame.rect
        return result.isEmpty ? .null : result
    }

    @discardableResult
    private func render(_ layer: SimpleLayer, _ transform: LoomTransform, opacity: Float = 1, snapshot: Bool = false) -> Bool {
        let id = canvas.layer.id
        return use(layer) { loom_picture_host_draw($0, Self.read, Self.paint, id, LoomPictureTransform(transform), opacity, capture, snapshot) }
    }

    static func flattened(_ layer: SimpleLayer, area: CGRect, scale: CGFloat, forCapture: Bool = false, snapshot: Bool = false) -> (image: LoomPixelImage, frame: CGRect)? {
        guard !area.isNull else { return nil }
        let raster = LoomLayerRaster()
        var used = scale
        raster.canvas = LoomLayerCanvas(fitting: area, scale: &used)
        raster.capture = forCapture
        guard raster.canvas != nil, raster.render(layer, LoomTransform(scaleX: used, y: used), snapshot: snapshot) else { return nil }
        return picture(raster.canvas, scale: used)
    }

    private static func picture(_ canvas: LoomLayerCanvas, scale: CGFloat) -> (image: LoomPixelImage, frame: CGRect)? {
        let frame = canvas.frame
        return canvas.image().map { ($0, CGRect(x: frame.minX / scale, y: frame.minY / scale, width: frame.width / scale, height: frame.height / scale)) }
    }

    static func composed(_ hosted: [(layer: SimpleLayer, frame: CGRect, scale: CGSize, opacity: Float)], over document: LoomPixelImage, scale: CGFloat, origin: CGPoint) -> LoomPixelImage? {
        let bounds = CGRect(origin: origin, size: document.pixelSize)
        let raster = LoomLayerRaster()
        raster.canvas = LoomLayerCanvas(covering: bounds)
        guard raster.canvas != nil else { return nil }
        draw(document, in: bounds, into: &raster.canvas, .identity, nearest: true, tint: nil, clip: nil)
        let device = LoomTransform(scaleX: scale, y: scale)
        for item in hosted {
            let shift = LoomTransform(scaleX: item.scale.width, y: item.scale.height).concatenating(LoomTransform(translationX: item.frame.minX, y: item.frame.minY))
            raster.render(item.layer, shift.concatenating(device), opacity: item.opacity)
        }
        return raster.canvas.image()
    }

    static func snapshot(_ layer: SimpleLayer) -> LoomLayerStill? {
        let area = measure(layer, scale: 1, visible: nil).frame.rect
        return flattened(layer, area: area, scale: max(1, SimpleLayer.screenScale), snapshot: true).map { LoomLayerStill(image: $0.image, frame: $0.frame) }
    }

    static func draw(_ picture: LoomPixelImage, in frame: CGRect, into canvas: inout LoomLayerCanvas, _ transform: LoomTransform, nearest: Bool, tint: LoomColor?, clip: LoomPictureCorners?) {
        guard frame.width > 0, frame.height > 0 else { return }
        var flags: UInt32 = nearest ? UInt32(LOOM_PICTURE_NEAREST) : 0
        if tint != nil { flags |= UInt32(LOOM_PICTURE_TINT) }
        if clip != nil { flags |= UInt32(LOOM_PICTURE_CLIP) }
        canvas.draw(picture) { id, rows, pixels in
            loom_picture_layer_pixels(id, rows, pixels, pixels.count, LoomPictureRect(frame), LoomPictureTransform(transform), flags,
                                           LoomPicturePixel(premultiplied(tint)), clip ?? .init())
        }
    }

    private static func draw(_ look: LoomGradientLayer.Look, round: LoomPictureCorners, into canvas: inout LoomLayerCanvas, _ transform: LoomTransform) {
        guard look.size.width > 0, look.size.height > 0, !look.colors.isEmpty else { return }
        let line = LoomPictureGradient(kind: look.type == .axial ? 0 : look.type == .radial ? 1 : 2,
                                       start_x: Double(look.start.x), start_y: Double(look.start.y), end_x: Double(look.end.x), end_y: Double(look.end.y))
        let colors = look.colors.flatMap { color -> [Float] in
            let parts = channels(color)
            return [Float(parts.blue), Float(parts.green), Float(parts.red), Float(parts.alpha)]
        }
        let places = look.locations ?? []
        canvas.edit { loom_picture_layer_gradient($0, LoomPictureTransform(transform), round, line, colors, colors.count, places, places.count) }
    }

    static func gradient(_ look: LoomGradientLayer.Look) -> LoomPixelImage? {
        let bounds = CGRect(origin: .zero, size: look.size)
        var scale = look.scale
        guard var canvas = LoomLayerCanvas(fitting: bounds, scale: &scale) else { return nil }
        let device = LoomTransform(scaleX: scale, y: scale)
        draw(look, round: LoomPictureCorners(frame: LoomPictureRect(bounds), radius: look.radius, bits: UInt32(look.corners.rawValue & 15)), into: &canvas, device)
        return canvas.image()
    }

    static func shape(_ look: LoomShapeLayer.Look) -> (image: LoomPixelImage, frame: CGRect)? {
        let area = area(look)
        var scale = look.scale
        guard !area.isNull, var canvas = LoomLayerCanvas(fitting: area, scale: &scale) else { return nil }
        draw(look, into: &canvas, LoomTransform(scaleX: scale, y: scale))
        return picture(canvas, scale: scale)
    }

    private static func draw(_ look: LoomShapeLayer.Look, into canvas: inout LoomLayerCanvas, _ transform: LoomTransform) {
        let style = LoomPicturePathStyle(fill: LoomPicturePixel(premultiplied(look.fill)), stroke: LoomPicturePixel(premultiplied(look.stroke)),
                                         width: Double(look.lineWidth), miter: Double(look.miterLimit), start: Double(look.strokeStart), end: Double(look.strokeEnd),
                                         cap: UInt32(look.cap.rawValue), join: UInt32(look.join.rawValue), even_odd: look.rule == .evenOdd)
        let path = look.path.layerElements
        canvas.edit { loom_picture_layer_path($0, LoomPictureTransform(transform), style, path, path.count) }
    }

    static func border(_ look: LoomBorderLook) -> LoomPixelImage? {
        let bounds = CGRect(origin: .zero, size: look.size)
        var scale = look.scale
        guard var canvas = LoomLayerCanvas(fitting: bounds, scale: &scale) else { return nil }
        let device = LoomTransform(scaleX: scale, y: scale)
        let outer = LoomPictureCorners(frame: LoomPictureRect(bounds), radius: look.radius, bits: UInt32(look.corners.rawValue & 15))
        canvas.edit { loom_picture_layer_border($0, LoomPictureTransform(device), outer, look.width, LoomPicturePixel(premultiplied(look.color))) }
        return canvas.image()
    }

    static func magnified(_ picture: LoomPixelImage, size: CGSize, scale: CGFloat) -> LoomPixelImage? {
        let bounds = CGRect(origin: .zero, size: size)
        var used = scale
        guard size.width * scale != CGFloat(picture.width), var canvas = LoomLayerCanvas(fitting: bounds, scale: &used) else { return nil }
        draw(picture, in: bounds, into: &canvas, LoomTransform(scaleX: used, y: used), nearest: true, tint: nil, clip: nil)
        return canvas.image()
    }
}

public extension SimpleLayer {
    var needsFlattening: Bool { runs?.pose.transition != nil || (mask != nil && stencil == nil && maskCorners == nil && !isOpenSlot) }
    private var isOpenSlot: Bool { slotFade.map { $0.shownFade == nil } == true }

    var paintedBorder: (image: LoomPixelImage, frame: CGRect)? {
        let width = shownBorderWidth
        guard width > 0, let color = shownBorderColor else {
            ring = nil
            return nil
        }
        let look = LoomBorderLook(size: runFrame.size, width: width, radius: shownCornerRadius, corners: maskedCorners, color: color, scale: Self.screenScale)
        if ring?.look != look { ring = LoomLayerRaster.border(look).map { (look, $0) } }
        return ring.map { ($0.image, CGRect(origin: .zero, size: look.size)) }
    }

    func flattened(scale: CGFloat, visible: CGRect) -> (image: LoomPixelImage, frame: CGRect)? {
        let place = runFrame
        if let flat, flat.scale == scale, flat.visible == visible, flat.place == place { return flat.content }
        let bounds = LoomLayerRaster.measure(self, scale: scale, visible: visible)
        guard !bounds.frame.rect.isEmpty else { return nil }
        if let flat, flat.scale == scale, flat.area == bounds.frame.rect, flat.place == place { return flat.content }
        let content = LoomLayerRaster.flattened(self, area: bounds.frame.rect, scale: scale)
        flat = bounds.hasPage ? nil : LoomFlatLayer(scale: scale, visible: visible, area: bounds.frame.rect, place: place, content: content)
        return content
    }
}

struct LoomBorderLook: Equatable {
    let size: CGSize
    let width: CGFloat
    let radius: CGFloat
    let corners: CACornerMask
    let color: LoomColor
    let scale: CGFloat
}

struct LoomFlatLayer {
    let scale: CGFloat
    let visible: CGRect
    let area: CGRect
    let place: CGRect
    let content: (image: LoomPixelImage, frame: CGRect)?
}
#endif

#if LOOM_PORTABLE
import CLoomBridge
import Foundation
import LoomApp; import LoomBridge
import LoomCore
import LoomGeometry
import LoomNavigation

extension LoomPictureRect {
    var rect: CGRect { CGRect(x: x, y: y, width: width, height: height) }

    init(_ rect: CGRect) {
        self.init(x: Double(rect.minX), y: Double(rect.minY), width: Double(rect.width), height: Double(rect.height))
    }
}

extension LoomPicturePixel {
    init(_ color: LoomColor?) {
        guard let parts = color?.components, parts.count == 2 || parts.count >= 4 else { self.init(); return }
        let gray = parts.count == 2
        self.init(blue: Float(parts[gray ? 0 : 2]), green: Float(parts[gray ? 0 : 1]), red: Float(parts[0]), alpha: Float(parts[gray ? 1 : 3]))
    }
}

struct LoomLayerCanvas {
    let layout: LoomPictureCanvas
    let layer: LoomBridgeObject
    var device: LoomTransform { LoomTransform(scaleX: layout.scale, y: layout.scale) }

    func image() -> LoomPixelImage? {
        let width = layout.width, height = layout.height
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        guard layer.use({ loom_bridge_read($0, &bytes, bytes.count) }) else { return nil }
        return LoomBitmap.image(bytes, width: width, height: height, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
    }
}

extension LoomLayerCanvas {
    init?(covering frame: CGRect, scale: CGFloat? = nil) {
        layout = loom_picture_layer_open(LoomPictureRect(frame), scale ?? 1, scale != nil)
        guard let opened = try? LoomBridgeObject(layout.answer) else { return nil }
        layer = opened
    }
}

final class LoomLayerRaster {
    private static let lock = NSLock()
    private static var hosts: [UInt64: LoomLayerRaster] = [:]
    private static let read: LoomPictureHostRead = { host, index, measuring in
        LoomLayerRaster.lock.withLock { LoomLayerRaster.hosts[host] }?.node(index, measuring: measuring) ?? LoomPictureHostLayer()
    }
    private var layers: [SimpleLayer] = []
    private(set) var canvas: LoomLayerCanvas!

    private func node(_ index: Int, measuring: Bool) -> LoomPictureHostLayer {
        let layer = layers[index], scroll = layer.playedScroll ?? .zero
        var n = LoomPictureHostLayer()
        n.hidden = layer.isHidden
        n.protectedContent = layer.isHeldFromCapture
        n.frame = LoomPictureRect(layer.runFrame)
        n.anchorX = layer.anchorPoint.x
        n.anchorY = layer.anchorPoint.y
        let t = layer.placedTransform, pose = layer.keyframes?.pose ?? .init(), slide = layer.slid ?? .zero
        n.transform = LoomPictureTransform(a: t.a, b: t.b, c: t.c, d: t.d, tx: t.tx, ty: t.ty)
        n.played = LoomPictureRect(x: pose.offset.x, y: pose.offset.y, width: pose.scale.width, height: pose.scale.height)
        n.slideX = slide.x
        n.slideY = slide.y
        n.scrollX = scroll.x
        n.scrollY = scroll.y
        n.clips = layer.masksToBounds
        n.width = layer.shownBorderWidth
        n.gradient = layer is LoomGradientLayer
        if let color = layer.shownBackground {
            n.hasFill = true
            if !measuring { n.fill = LoomPicturePixel(color) }
        }
        if !measuring {
            n.opacity = layer.shownOpacity
            n.radius = layer.shownCornerRadius
            n.corners = UInt32(layer.maskedCorners.rawValue & 15)
            n.hard = layer.edgeAntialiasingMask.isEmpty
            if n.width > 0, let color = layer.shownBorderColor {
                n.hasBorder = true
                n.border = LoomPicturePixel(color)
            }
        }
        if let image = layer.picture {
            n.hasPicture = true
            n.picture = LoomLayerImage(width: Double(image.width), height: Double(image.height), scale: layer.contentsScale, gravity: layer.contentsGravity.rawValue, minifyNearest: layer.minificationFilter == .nearest, magnifyNearest: layer.magnificationFilter == .nearest)
        }
        if let shape = layer as? LoomShapeLayer, let path = shape.shownPath {
            n.hasPath = true
            if measuring {
                let reach = (shape.shownStroke == nil ? 0 : shape.shownLineWidth) / 2 * max(1, shape.lineJoin == .miter ? shape.shownMiterLimit : 1.5)
                let bounds = path.boundingBoxOfPath.insetBy(dx: -reach, dy: -reach)
                n.path = LoomPictureRect(bounds.offsetBy(dx: scroll.x, dy: scroll.y))
            }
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
        if index == 0, layers.count > 1 { layers.removeSubrange(1...) }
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

    private static func transform(_ t: LoomTransform, into b: inout [UInt8]) { [t.a, t.b, t.c, t.d, t.tx, t.ty].forEach { LoomBitmapContext.f64($0, into: &b) } }
    private static func color(_ c: LoomColor?, into b: inout [UInt8]) { let p = LoomPicturePixel(c); [p.blue, p.green, p.red, p.alpha].forEach { LoomBitmapContext.int($0.bitPattern, into: &b) } }
    private static func corners(_ f: CGRect, _ r: CGFloat, _ c: CACornerMask, into b: inout [UInt8]) { LoomBitmapContext.frame(f, into: &b); LoomBitmapContext.f64(r, into: &b); b.append(UInt8(c.rawValue & 15)) }

    private static func gradientBody(_ layer: LoomGradientLayer?, into b: inout [UInt8]) {
        guard let layer else { b.append(0); return }
        let size = layer.runFrame.size, colors = layer.shownColors
        guard size.width > 0, size.height > 0, !colors.isEmpty else { b.append(0); return }
        b.append(1)
        b.append(layer.type == .axial ? 0 : layer.type == .radial ? 1 : 2)
        let start = layer.shownStartPoint, end = layer.shownEndPoint
        [start.x, start.y, end.x, end.y].forEach { LoomBitmapContext.f64($0, into: &b) }
        LoomBitmapContext.int(UInt32(colors.count), into: &b)
        colors.forEach { color($0, into: &b) }
        let places = layer.shownLocations ?? []
        LoomBitmapContext.int(UInt32(places.count), into: &b)
        places.forEach { LoomBitmapContext.int($0.bitPattern, into: &b) }
    }

    private static func pathBody(_ layer: LoomShapeLayer?, into b: inout [UInt8]) {
        guard let layer, let path = layer.shownPath else { b.append(0); return }
        b.append(1)
        color(layer.shownFill, into: &b)
        color(layer.shownStroke, into: &b)
        [layer.shownLineWidth, layer.shownMiterLimit, layer.shownStrokeStart, layer.shownStrokeEnd].forEach { LoomBitmapContext.f64($0, into: &b) }
        b += [UInt8(layer.lineCap.rawValue), UInt8(layer.lineJoin.rawValue), layer.fillRule == .evenOdd ? 1 : 0]
        LoomBitmapContext.path(path, into: &b)
    }

    private static func layerDraw(_ canvas: LoomLayerCanvas, _ op: UInt8, _ write: (inout [UInt8]) -> Void) {
        _ = canvas.layer.use { id in var b: [UInt8] = [3]; LoomBitmapContext.int(id, into: &b); b.append(op); write(&b); return LoomBitmapContext.render(b) }
    }

    func render(_ layer: SimpleLayer, scale: CGFloat, origin: CGPoint = .zero, stretch: CGSize = CGSize(width: 1, height: 1), opacity: Float = 1, capture: Bool = false, snapshot: Bool = false, visible: CGRect = .zero, cached: CGRect = .zero) -> LoomPictureDrawingResult? {
        let host = UInt64(UInt(bitPattern: ObjectIdentifier(self)))
        layers.append(layer)
        Self.lock.withLock { Self.hosts[host] = self }
        defer {
            Self.lock.withLock { Self.hosts[host] = nil }
            layers.removeAll(keepingCapacity: true)
        }
        let placement = LoomPictureRect(x: origin.x, y: origin.y, width: stretch.width, height: stretch.height)
        let drawing = loom_picture_host_draw(host, Self.read, canvas?.layer.id ?? 0, placement, scale, opacity, capture, snapshot, LoomPictureRect(visible), LoomPictureRect(cached))
        if drawing.reused { return drawing }
        if canvas == nil {
            guard let opened = try? LoomBridgeObject(drawing.canvas.answer) else { return nil }
            canvas = LoomLayerCanvas(layout: drawing.canvas, layer: opened)
        }
        guard drawing.plan != 0 else { return drawing.requests.state == LOOM_BRIDGE_DONE ? drawing : nil }
        defer { _ = loom_bridge_free(drawing.plan) }
        guard let bytes = try? drawing.requests.bytes() else { return nil }
        var r = LoomRustReader(bytes)
        var b: [UInt8] = [4]
        LoomBitmapContext.int(drawing.plan, into: &b)
        LoomBitmapContext.int(drawing.count, into: &b)
        func put(_ image: LoomPixelImage?) -> Bool {
            guard let image, let grid = LoomPixelGrid(image) else { b.append(0); return false }
            b.append(1); LoomBitmapContext.grid(grid, into: &b); return true
        }
        for _ in 0 ..< drawing.count {
            guard let index = r.count(), let kind = r.byte(), layers.indices.contains(index) else { return nil }
            let node = layers[index]
            switch kind {
            case 0: Self.gradientBody(node as? LoomGradientLayer, into: &b)
            case 1: Self.pathBody(node as? LoomShapeLayer, into: &b)
            case 2: guard let s = r.double() else { return nil }; let v = (node as? LoomLayerHostRootLayer)?.host?.view; _ = put(capture ? v?.capture(scale: s) : v?.nextPicture(scale: s))
            case 3: if put(node.picture) { if let tint = node.contentsTint { b.append(1); Self.color(tint, into: &b) } else { b.append(0) } }
            case 4: _ = put(node.runs?.pose.transition?.image)
            default: return nil
            }
        }
        return LoomBitmapContext.render(b) == [1] ? drawing : nil
    }

    static func flattened(_ layer: SimpleLayer, area: CGRect? = nil, scale: CGFloat, visible: CGRect = .zero, forCapture: Bool = false, snapshot: Bool = false) -> (image: LoomPixelImage, frame: CGRect)? {
        let cacheable = !snapshot && !forCapture && area == nil
        let place = cacheable ? layer.runFrame : .zero
        let cached = cacheable && layer.flat?.scale == scale && layer.flat?.place == place ? layer.flat : nil
        if let cached, cached.visible == visible { return cached.content }
        let raster = LoomLayerRaster()
        if let area { raster.canvas = LoomLayerCanvas(covering: area, scale: scale) }
        if area != nil, raster.canvas == nil { return nil }
        guard let drawing = raster.render(layer, scale: raster.canvas?.layout.scale ?? scale, capture: forCapture, snapshot: snapshot, visible: visible, cached: cached?.area ?? .zero) else { return nil }
        if drawing.reused { return cached?.content }
        let content = raster.canvas.image().map { (image: $0, frame: raster.canvas.layout.frame.rect) }
        if cacheable {
            layer.flat = drawing.hasPage ? nil : LoomFlatLayer(scale: scale, visible: visible, area: drawing.area.rect, place: place, content: content)
        }
        return content
    }

    private init() {}

    init?(over document: LoomPixelImage, origin: CGPoint) {
        let bounds = CGRect(origin: origin, size: document.pixelSize)
        guard let page = LoomLayerCanvas(covering: bounds) else { return nil }
        canvas = page
        Self.draw(document, in: bounds, into: page, .identity, nearest: true)
    }

    static func snapshot(_ layer: SimpleLayer) -> (image: LoomPixelImage, frame: CGRect)? {
        flattened(layer, scale: max(1, SimpleLayer.screenScale), snapshot: true)
    }

    static func draw(_ picture: LoomPixelImage, in frame: CGRect, into canvas: LoomLayerCanvas, _ transform: LoomTransform, nearest: Bool, opacity: Float = 1) {
        guard frame.width > 0, frame.height > 0, let grid = LoomPixelGrid(picture) else { return }
        layerDraw(canvas, 3) { b in
            LoomBitmapContext.grid(grid, into: &b); LoomBitmapContext.frame(frame, into: &b); Self.transform(transform, into: &b); b.append(nearest ? 1 : 0)
            LoomBitmapContext.int(opacity.bitPattern, into: &b)
        }
    }

    static func border(_ look: LoomBorderLook) -> LoomPixelImage? {
        let bounds = CGRect(origin: .zero, size: look.size)
        guard let canvas = LoomLayerCanvas(covering: bounds, scale: look.scale) else { return nil }
        layerDraw(canvas, 0) { b in transform(canvas.device, into: &b); corners(bounds, look.radius, look.corners, into: &b); LoomBitmapContext.f64(look.width, into: &b); color(look.color, into: &b) }
        return canvas.image()
    }

    static func magnified(_ picture: LoomPixelImage, size: CGSize, scale: CGFloat) -> LoomPixelImage? {
        let bounds = CGRect(origin: .zero, size: size)
        guard size.width * scale != CGFloat(picture.width), let canvas = LoomLayerCanvas(covering: bounds, scale: scale) else { return nil }
        draw(picture, in: bounds, into: canvas, canvas.device, nearest: true)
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
        LoomLayerRaster.flattened(self, scale: scale, visible: visible)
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

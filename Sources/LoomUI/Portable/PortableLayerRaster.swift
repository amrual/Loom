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

    init?(covering frame: CGRect, scale: CGFloat? = nil) {
        layout = loom_picture_layer_open(LoomPictureRect(frame), scale ?? 1, scale != nil)
        guard let opened = try? LoomBridgeObject(layout.answer) else { return nil }
        layer = opened
    }

    func image() -> LoomPixelImage? {
        let width = layout.width, height = layout.height
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        guard layer.use({ loom_bridge_read($0, &bytes, bytes.count) }) else { return nil }
        return LoomBitmap.image(bytes, width: width, height: height, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB)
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
        if let shape = layer as? LoomShapeLayer {
            let look = measuring ? shape.look : nil
            n.hasPath = measuring ? look != nil : shape.shownPath != nil
            if let look { n.path = LoomPictureRect(Self.area(look).offsetBy(dx: scroll.x, dy: scroll.y)) }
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

    private static func area(_ look: LoomShapeLayer.Look) -> CGRect {
        let reach = (look.stroke == nil ? 0 : look.lineWidth) / 2 * max(1, look.join == .miter ? look.miterLimit : 1.5)
        return look.path.boundingBoxOfPath.insetBy(dx: -reach, dy: -reach)
    }

    private static func transform(_ t: LoomTransform, into b: inout [UInt8]) { [t.a, t.b, t.c, t.d, t.tx, t.ty].forEach { LoomBitmapContext.f64($0, into: &b) } }
    private static func color(_ c: LoomColor?, into b: inout [UInt8]) { let p = LoomPicturePixel(c); [p.blue, p.green, p.red, p.alpha].forEach { LoomBitmapContext.int($0.bitPattern, into: &b) } }
    private static func corners(_ f: CGRect, _ r: CGFloat, _ c: CACornerMask, into b: inout [UInt8]) { LoomBitmapContext.frame(f, into: &b); LoomBitmapContext.f64(r, into: &b); b.append(UInt8(c.rawValue & 15)) }
    private static func gradientBody(_ l: LoomGradientLayer.Look, into b: inout [UInt8]) {
        b.append(l.type == .axial ? 0 : l.type == .radial ? 1 : 2)
        [l.start.x, l.start.y, l.end.x, l.end.y].forEach { LoomBitmapContext.f64($0, into: &b) }
        LoomBitmapContext.int(UInt32(l.colors.count), into: &b); l.colors.forEach { color($0, into: &b) }
        let places = l.locations ?? []; LoomBitmapContext.int(UInt32(places.count), into: &b); places.forEach { LoomBitmapContext.int($0.bitPattern, into: &b) }
    }
    private static func pathBody(_ l: LoomShapeLayer.Look, into b: inout [UInt8]) {
        color(l.fill, into: &b); color(l.stroke, into: &b)
        [l.lineWidth, l.miterLimit, l.strokeStart, l.strokeEnd].forEach { LoomBitmapContext.f64($0, into: &b) }
        b += [UInt8(l.cap.rawValue), UInt8(l.join.rawValue), l.rule == .evenOdd ? 1 : 0]; LoomBitmapContext.path(l.path, into: &b)
    }
    private static func layerDraw(_ canvas: LoomLayerCanvas, _ op: UInt8, _ write: (inout [UInt8]) -> Void) {
        _ = canvas.layer.use { id in var b: [UInt8] = [3]; LoomBitmapContext.int(id, into: &b); b.append(op); write(&b); return LoomBitmapContext.render(b) }
    }

    static func measure(_ layer: SimpleLayer, scale: CGFloat, visible: CGRect?) -> LoomPictureHostArea {
        LoomLayerRaster().use(layer) { loom_picture_host_area($0, read, visible == nil, LoomPictureRect(visible ?? .zero), scale) }
    }

    func render(_ layer: SimpleLayer, scale: CGFloat, origin: CGPoint = .zero, stretch: CGSize = CGSize(width: 1, height: 1), opacity: Float = 1, capture: Bool = false, snapshot: Bool = false) -> Bool {
        canvas.layer.use { id in
            use(layer) { host in
                guard let bytes = try? loom_picture_host_draw(host, Self.read, id, LoomPictureRect(x: origin.x, y: origin.y, width: stretch.width, height: stretch.height), scale, opacity, capture, snapshot).bytes() else { return false }
                var r = LoomRustReader(bytes)
                guard let tag = r.byte() else { return false }
                if tag < 2 { return tag == 1 }
                guard tag == 2, let plan = r.integer(8), let count = r.count() else { return false }
                defer { _ = loom_bridge_free(plan) }
                var b: [UInt8] = [4]; LoomBitmapContext.int(plan, into: &b); LoomBitmapContext.int(UInt32(count), into: &b)
                func put(_ image: LoomPixelImage?) -> Bool {
                    guard let image, let grid = LoomPixelGrid(image) else { b.append(0); return false }
                    b.append(1); LoomBitmapContext.grid(grid, into: &b); return true
                }
                for _ in 0 ..< count {
                    guard let index = r.count(), let kind = r.byte(), layers.indices.contains(index) else { return false }
                    let node = layers[index]
                    switch kind {
                    case 0: if let l = (node as? LoomGradientLayer)?.look, l.size.width > 0, l.size.height > 0, !l.colors.isEmpty { b.append(1); Self.gradientBody(l, into: &b) } else { b.append(0) }
                    case 1: if let l = (node as? LoomShapeLayer)?.look { b.append(1); Self.pathBody(l, into: &b) } else { b.append(0) }
                    case 2: guard let s = r.double() else { return false }; let v = (node as? LoomLayerHostRootLayer)?.host?.view; _ = put(capture ? v?.capture(scale: s) : v?.nextPicture(scale: s))
                    case 3: if put(node.picture) { if let tint = node.contentsTint { b.append(1); Self.color(tint, into: &b) } else { b.append(0) } }
                    case 4: _ = put(node.runs?.pose.transition?.image)
                    default: return false
                    }
                }
                return LoomBitmapContext.render(b) == [1]
            }
        }
    }

    static func flattened(_ layer: SimpleLayer, area: CGRect, scale: CGFloat, forCapture: Bool = false, snapshot: Bool = false) -> (image: LoomPixelImage, frame: CGRect)? {
        guard let canvas = LoomLayerCanvas(covering: area, scale: scale) else { return nil }
        let raster = LoomLayerRaster()
        raster.canvas = canvas
        guard raster.render(layer, scale: canvas.layout.scale, capture: forCapture, snapshot: snapshot) else { return nil }
        return canvas.image().map { ($0, canvas.layout.frame.rect) }
    }

    private init() {}

    init?(over document: LoomPixelImage, origin: CGPoint) {
        let bounds = CGRect(origin: origin, size: document.pixelSize)
        guard let page = LoomLayerCanvas(covering: bounds) else { return nil }
        canvas = page
        Self.draw(document, in: bounds, into: page, .identity, nearest: true)
    }

    static func snapshot(_ layer: SimpleLayer) -> (image: LoomPixelImage, frame: CGRect)? {
        let area = measure(layer, scale: 1, visible: nil).frame.rect
        return flattened(layer, area: area, scale: max(1, SimpleLayer.screenScale), snapshot: true)
    }

    static func draw(_ picture: LoomPixelImage, in frame: CGRect, into canvas: LoomLayerCanvas, _ transform: LoomTransform, nearest: Bool, opacity: Float = 1) {
        guard frame.width > 0, frame.height > 0, let grid = LoomPixelGrid(picture) else { return }
        layerDraw(canvas, 3) { b in
            LoomBitmapContext.grid(grid, into: &b); LoomBitmapContext.frame(frame, into: &b); Self.transform(transform, into: &b); b.append(nearest ? 1 : 0)
            LoomBitmapContext.int(opacity.bitPattern, into: &b)
        }
    }

    static func gradient(_ look: LoomGradientLayer.Look) -> LoomPixelImage? {
        let bounds = CGRect(origin: .zero, size: look.size)
        guard let canvas = LoomLayerCanvas(covering: bounds, scale: look.scale) else { return nil }
        if look.size.width > 0, look.size.height > 0, !look.colors.isEmpty {
            layerDraw(canvas, 1) { b in transform(canvas.device, into: &b); corners(bounds, look.radius, look.corners, into: &b); gradientBody(look, into: &b) }
        }
        return canvas.image()
    }

    static func shape(_ look: LoomShapeLayer.Look) -> (image: LoomPixelImage, frame: CGRect)? {
        guard let canvas = LoomLayerCanvas(covering: area(look), scale: look.scale) else { return nil }
        layerDraw(canvas, 2) { b in transform(canvas.device, into: &b); pathBody(look, into: &b) }
        return canvas.image().map { ($0, canvas.layout.frame.rect) }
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

#if LOOM_PORTABLE
import Foundation
import LoomApp; import LoomBridge; import LoomCore; import LoomGeometry

public typealias CGPath = LoomShapePath

public extension LoomShapePath {
    init(roundedRect rect: CGRect, cornerWidth: CGFloat, cornerHeight: CGFloat, transform: CGAffineTransform?) {
        let r = rect.standardized, w = max(0, min(cornerWidth, r.width / 2)), h = max(0, min(cornerHeight, r.height / 2))
        if w > 0, h > 0 { self.init(roundedRect: r, topLeading: (w, h), topTrailing: (w, h), bottomTrailing: (w, h), bottomLeading: (w, h)) }
        else { self.init(); add(rect: r) }
        if let transform { self = mapped { $0.applying(transform) } }
    }
    internal mutating func add(rect: CGRect) {
        elements += [.move(rect.origin), .line(CGPoint(x: rect.maxX, y: rect.minY)), .line(CGPoint(x: rect.maxX, y: rect.maxY)), .line(CGPoint(x: rect.minX, y: rect.maxY)), .close]
    }
}

public typealias LoomContextNativeShape = Never
public typealias LoomContextNativeColor = Never
enum LoomContextTextSource { case lines(LoomHostTextLayout?, [LoomContextTexts.Picture], CGPoint) }
extension LoomContextText { init(_ lines: LoomHostTextLayout?, pictures: [LoomContextTexts.Picture], at point: CGPoint) { self.init(.lines(lines, pictures, point)) } }
extension LoomContextColor { var color: LoomColor { switch self { case let .coreGraphics(c): return c; case let .native(n): switch n {} } } }

public struct LoomContextCanvas: LoomPaintCanvas {
    public typealias Shape = LoomContextShape
    public typealias Color = LoomContextColor

    private final class Batch {
        let layer: LoomBridgeObject
        var ops: [UInt8] = [], count: UInt32 = 0, cached: (frame: CGRect, scale: CGFloat)?
        init(_ layer: LoomBridgeObject) { self.layer = layer }
        func emit(_ tag: UInt8, invalidates: Bool = false, _ write: (inout [UInt8]) -> Void = { _ in }) {
            count += 1; ops.append(tag); write(&ops); if invalidates { cached = nil }
        }
        @discardableResult
        func flush(_ needBounds: Bool = false) -> (frame: CGRect, scale: CGFloat) {
            if needBounds, let cached { return cached }
            if !needBounds, count == 0 { return cached ?? (.zero, 0) }
            guard let bytes = layer.use({ id in
                var p: [UInt8] = [2]; p.reserveCapacity(13 + ops.count)
                LoomBitmapContext.int(id, into: &p); LoomBitmapContext.int(count, into: &p); p.append(contentsOf: ops)
                ops.removeAll(keepingCapacity: true); count = 0
                return LoomBitmapContext.render(p)
            }), var r = Optional(LoomRustReader(bytes)), let frame = r.rect(), let scale = r.double() else { cached = nil; return (.zero, 0) }
            let result = (frame, CGFloat(scale)); cached = result; return result
        }
    }

    private let batch: Batch
    let texts: LoomContextTexts
    init(layer: LoomBridgeObject, texts: LoomContextTexts) { batch = Batch(layer); self.texts = texts }
    func flush() { batch.flush() }

    private func color(_ tag: UInt8, _ color: LoomColor) {
        batch.emit(tag) { b in
            let p = color.components, gray = p?.count == 2
            let c: [CGFloat] = p.flatMap { $0.count == 2 || $0.count >= 4 ? [$0[gray ? 0 : 2], $0[gray ? 0 : 1], $0[0], $0[gray ? 1 : 3]] : nil } ?? [0, 0, 0, 0]
            c.forEach { LoomBitmapContext.f64($0, into: &b) }
        }
    }

    public func save() { batch.emit(0) }
    public func restore() { batch.emit(1, invalidates: true) }
    public func translate(x: CGFloat, y: CGFloat) { concatenate(CGAffineTransform(translationX: x, y: y)) }
    public func scale(x: CGFloat, y: CGFloat) { concatenate(CGAffineTransform(scaleX: x, y: y)) }
    public func concatenate(_ transform: CGAffineTransform) { batch.emit(2, invalidates: true) { LoomBitmapContext.affine(transform, into: &$0) } }
    public func setFill(_ color: Color) { self.color(3, color.color) }
    public func setStroke(_ color: Color) { self.color(4, color.color) }
    public func setLine(width: CGFloat) { batch.emit(5) { LoomBitmapContext.f64(width, into: &$0) } }
    public func setLine(cap: LoomStrokeCap) { batch.emit(6) { $0.append(UInt8(cap.rawValue)) } }
    public func setLine(join: LoomStrokeJoin) { batch.emit(7) { $0.append(UInt8(join.rawValue)) } }
    public func setLine(dash: [CGFloat]) { batch.emit(8) { b in LoomBitmapContext.int(UInt32(dash.count), into: &b); dash.forEach { LoomBitmapContext.f64($0, into: &b) } } }

    private func draw(_ shape: Shape, _ mode: UInt8, width: CGFloat = 0) {
        batch.emit(9, invalidates: mode == 0) { b in
            b.append(mode); if mode == 2 { LoomBitmapContext.f64(width, into: &b) }
            switch shape {
            case let .rect(frame): b.append(0); LoomBitmapContext.frame(frame, into: &b)
            case let .ellipse(frame): b.append(1); LoomBitmapContext.frame(frame, into: &b)
            case let .path(path): b.append(2); LoomBitmapContext.path(path, into: &b)
            case let .native(never): switch never {}
            }
        }
    }

    public func fill(_ shape: Shape) { draw(shape, 1) }
    public func fill(rect: CGRect) { draw(.rect(rect), 1) }
    public func stroke(_ shape: Shape, width: CGFloat) { draw(shape, 2, width: width) }
    public func clip(to shape: Shape) { draw(shape, 0) }
    public func clip(to rect: CGRect, mask: LoomPixelImage) { draw(mask, rect, 0) }

    private func draw(_ picture: LoomPixelImage, _ frame: CGRect, _ source: UInt8) {
        guard let grid = LoomPixelGrid(picture) else { return }
        batch.emit(10, invalidates: source == 0) { b in b.append(source); LoomBitmapContext.frame(frame, into: &b); LoomBitmapContext.grid(grid, into: &b) }
    }

    public func draw(text: LoomContextText, dirtyRect: CGRect) {
        let unit = batch.flush(true).scale
        guard unit > 0 else { return }
        func show(_ picture: LoomContextTexts.Picture?, at point: CGPoint) {
            guard let picture else { return }
            let frame = picture.frame.offsetBy(dx: point.x, dy: point.y)
            if frame.intersects(dirtyRect) { draw(picture.image, frame, 1) }
        }
        switch text.storage {
        case let .point(label, point):
            show(texts.picture(of: label, width: .greatestFiniteMagnitude, scale: unit), at: point)
        case let .rect(label, rect):
            save(); clip(to: .rect(rect)); show(texts.picture(of: label, width: rect.width, scale: unit), at: rect.origin); restore()
        case let .native(.lines(layout, pictures, point)):
            if let layout, CGRect(origin: point, size: layout.size).insetBy(dx: -2, dy: -2).intersects(dirtyRect) {
                let place = LoomContextTexts.settled(point, scale: unit)
                show(LoomContextTexts.picture(of: layout, scale: unit, within: dirtyRect.offsetBy(dx: -place.x, dy: -place.y)), at: place)
            }
            for picture in pictures { show(picture, at: point) }
        }
    }

    public func draw(ink: LoomPictureDrawing.Page, dirtyRect: CGRect) {
        let bounds = batch.flush(true)
        guard bounds.scale > 0, let picture = ink.picture(in: dirtyRect.intersection(bounds.frame).intersection(ink.drawnFrame), scale: bounds.scale) else { return }
        draw(picture.image, picture.frame, 2)
    }
}
#endif

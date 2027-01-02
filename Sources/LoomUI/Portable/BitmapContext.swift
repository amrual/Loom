#if LOOM_PORTABLE
import CLoomBridge
import Foundation
import LoomApp; import LoomCore
import LoomGeometry

final class LoomBitmapContext: LoomDrawingContext {
    private typealias State = (ctm: CGAffineTransform, device: CGAffineTransform, clipBox: CGRect, quality: LoomPictureDrawing.Quality)

    private let width: Int, height: Int, packedRows: Bool
    private var ops: [UInt8] = [], opCount: UInt32 = 0, images: [LoomPixelGrid] = []
    private var stateOps: [UInt8] = [], stateOpCount: UInt32 = 0, stateHandle: UInt64 = 0, cached: State?, hasPath = false
    private var flip: CGAffineTransform { CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: CGFloat(height)) }

    init?(width: Int, height: Int) {
        guard width > 0, height > 0, LoomRuntimeLimits.bitmap(width: CGFloat(width), height: CGFloat(height), scale: 1) != nil else { return nil }
        (self.width, self.height, packedRows) = (width, height, LoomPixelImage.packsBGRARows)
        cached = (.identity, flip, CGRect(x: 0, y: 0, width: width, height: height), .automatic)
    }

    deinit { if stateHandle != 0 { loom_bridge_free(stateHandle) } }

    private func emit(_ tag: UInt8) { opCount += 1; ops.append(tag) }
    private func emitState(_ tag: UInt8, invalidates: Bool = true, _ write: (inout [UInt8]) -> Void = { _ in }) {
        let start = ops.count; emit(tag); write(&ops); stateOpCount += 1; stateOps.append(contentsOf: ops[start...])
        if invalidates { cached = nil }
    }
    static func int<T: FixedWidthInteger>(_ v: T, into b: inout [UInt8]) { for s in stride(from: 0, to: T.bitWidth, by: 8) { b.append(UInt8(truncatingIfNeeded: v >> s)) } }
    static func f64(_ v: CGFloat, into b: inout [UInt8]) { int(Double(v).bitPattern, into: &b) }
    static func frame(_ r: CGRect, into b: inout [UInt8]) { [r.minX, r.minY, r.width, r.height].forEach { f64($0, into: &b) } }
    private static func rect(_ r: CGRect, into b: inout [UInt8]) { if r.isNull { b.append(0) } else if r.isInfinite { b.append(2) } else { b.append(1); [r.origin.x, r.origin.y, r.size.width, r.size.height].forEach { f64($0, into: &b) } } }
    static func affine(_ t: CGAffineTransform, into b: inout [UInt8]) { [t.a, t.b, t.c, t.d, t.tx, t.ty].forEach { f64($0, into: &b) } }
    static func grid(_ g: LoomPixelGrid, into b: inout [UInt8]) { [g.width, g.height, g.bytesPerRow, g.pixels.count].forEach { int(UInt32($0), into: &b) }; b.append(contentsOf: g.pixels) }
    static func path(_ p: CGPath, into b: inout [UInt8]) {
        int(UInt32(p.elements.count), into: &b)
        for e in p.elements {
            switch e {
            case let .move(pt): b.append(0); f64(pt.x, into: &b); f64(pt.y, into: &b)
            case let .line(pt): b.append(1); f64(pt.x, into: &b); f64(pt.y, into: &b)
            case let .curve(a, c, d): b.append(2); [a.x, a.y, c.x, c.y, d.x, d.y].forEach { f64($0, into: &b) }
            case .close: b.append(3)
            }
        }
    }
    static func render(_ b: [UInt8]) -> [UInt8]? { try? loom_picture_context_render(b, b.count).bytes() }

    private func queryState() -> State {
        if let cached { return cached }
        let fallback: State = (.identity, flip, CGRect(x: 0, y: 0, width: width, height: height), .automatic)
        func readAffine(_ r: inout LoomRustReader) -> CGAffineTransform? {
            guard let a = r.double(), let b = r.double(), let c = r.double(), let d = r.double(), let tx = r.double(), let ty = r.double() else { return nil }
            return CGAffineTransform(a: a, b: b, c: c, d: d, tx: tx, ty: ty)
        }
        var b: [UInt8] = [1]; b.reserveCapacity(21 + stateOps.count)
        Self.int(stateHandle, into: &b); Self.int(UInt32(width), into: &b); Self.int(UInt32(height), into: &b)
        Self.int(stateOpCount, into: &b); b.append(contentsOf: stateOps)
        stateOps.removeAll(keepingCapacity: true); stateOpCount = 0
        guard let bytes = Self.render(b) else { return fallback }
        var r = LoomRustReader(bytes)
        guard let id = r.integer(8), let ctm = readAffine(&r), let device = readAffine(&r),
              let tag = r.byte(), let clip: CGRect = (tag == 0 ? .null : tag == 2 ? .infinite : tag == 1 ? r.rect() : nil),
              let q = r.byte().map(Int.init), LoomPictureDrawing.qualities.indices.contains(q) else { return fallback }
        stateHandle = id; let state: State = (ctm, device, clip, LoomPictureDrawing.qualities[q]); cached = state; return state
    }

    private func addImage(_ image: LoomPixelImage) -> UInt32? {
        guard let grid = LoomPixelGrid(image), grid.holdsItsRows else { return nil }
        defer { images.append(grid) }; return UInt32(images.count)
    }

    var boundingBoxOfClipPath: CGRect { queryState().clipBox }
    var ctm: CGAffineTransform { queryState().ctm }
    var interpolationQuality: LoomPictureDrawing.Quality {
        get { queryState().quality }
        set { emitState(9) { $0.append(UInt8(LoomPictureDrawing.qualities.firstIndex(of: newValue) ?? 0)) } }
    }

    func saveGState() { emitState(0, invalidates: false) }
    func restoreGState() { emitState(1) }
    func translateBy(x: CGFloat, y: CGFloat) { emitState(2) { Self.f64(x, into: &$0); Self.f64(y, into: &$0) } }
    func scaleBy(x: CGFloat, y: CGFloat) { emitState(3) { Self.f64(x, into: &$0); Self.f64(y, into: &$0) } }
    func concatenate(_ transform: CGAffineTransform) { emitState(4) { Self.affine(transform, into: &$0) } }
    func setFillColor(_ color: LoomColor) {
        emit(5); let c: [CGFloat] = color.components.flatMap { $0.count > 1 ? [$0.count == 4 ? $0[2] : $0[0], $0.count == 4 ? $0[1] : $0[0], $0[0], $0.last!] : nil } ?? [0, 0, 0, 1]
        c.forEach { Self.f64($0, into: &ops) }
    }
    func setBlendMode(_ mode: LoomPictureDrawing.Blend) { emit(6); ops.append(UInt8(LoomPictureDrawing.blends.firstIndex(of: mode) ?? 0)) }
    func setAllowsAntialiasing(_ allows: Bool) { emitState(7, invalidates: false) { $0.append(allows ? 1 : 0) } }
    func setShouldAntialias(_ antialiases: Bool) { emitState(8, invalidates: false) { $0.append(antialiases ? 1 : 0) } }
    func setAllowsFontSmoothing(_ allows: Bool) {}
    func setShouldSmoothFonts(_ smooths: Bool) {}
    func addRect(_ rect: CGRect) { hasPath = true; emitState(10, invalidates: false) { Self.rect(rect, into: &$0) } }
    func addRects(_ rects: [CGRect]) { rects.forEach(addRect) }

    func addPath(_ path: CGPath) { hasPath = true; emitState(11, invalidates: false) { Self.path(path, into: &$0) } }

    func clip(to rect: CGRect) { hasPath = false; emitState(12) { Self.rect(rect, into: &$0) } }
    func clip(to rect: CGRect, cornerRadius: CGFloat) { hasPath = false; emitState(13) { Self.rect(rect, into: &$0); Self.f64(cornerRadius, into: &$0) } }
    func clip(to rects: [CGRect]) { hasPath = false; emitState(14) { b in Self.int(UInt32(rects.count), into: &b); rects.forEach { Self.rect($0, into: &b) } } }
    func clip(using rule: LoomPathFillRule) { hasPath = false; emitState(15) { $0.append(rule == .evenOdd ? 1 : 0) } }
    func beginTransparencyLayer(auxiliaryInfo: Never?) { emitState(16, invalidates: false) }
    func endTransparencyLayer() { emitState(17) }
    func fill(_ rect: CGRect) { if hasPath { hasPath = false; stateOpCount += 1; stateOps += [18, 0] }; emit(18); Self.rect(rect, into: &ops) }
    func clear(_ rect: CGRect) { emit(19); Self.rect(rect, into: &ops) }
    func draw(_ image: LoomPixelImage, in rect: CGRect) { guard let idx = addImage(image) else { return }; emit(20); Self.int(idx, into: &ops); Self.rect(rect, into: &ops) }

    func draw(_ text: LoomHostTextLayout?, at origin: CGPoint, color: LoomColor = .black, in area: CGRect? = nil) {
        let device = queryState().device, scale = device.a, point = origin.applying(device), page = CGRect(x: 0, y: 0, width: width, height: height)
        let box = area.map { $0.applying(device).integral.intersection(page) } ?? page
        guard !box.isEmpty else { return }
        guard let text, scale > 0, device.d == scale, device.b == 0, device.c == 0,
              let image = (LoomPictureBackends.current as? LoomTextPictureBackend)?.image(
                  of: [LoomPlacedText(layout: text, origin: CGPoint(x: (point.x - box.minX) / scale, y: (point.y - box.minY) / scale), color: color)],
                  width: Int(box.width), height: Int(box.height), scale: scale),
              let idx = addImage(image) else { emit(22); return }
        emit(21); Self.int(idx, into: &ops); Self.rect(CGRect(x: box.minX, y: page.height - box.maxY, width: box.width, height: box.height), into: &ops); ops.append(1); Self.affine(flip, into: &ops)
    }

    func draw(_ ink: LoomPictureDrawing.Page, dirtyRect: CGRect) -> Bool {
        let state = queryState(), device = state.device, scale = abs(device.a * device.d - device.b * device.c).squareRoot()
        guard let picture = ink.picture(in: dirtyRect.intersection(state.clipBox), scale: scale), let idx = addImage(picture.image) else { return false }
        let upright = CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: picture.frame.minY + picture.frame.maxY)
        emit(21); Self.int(idx, into: &ops); Self.rect(picture.frame, into: &ops); ops.append(0); Self.affine(upright.concatenating(device), into: &ops)
        return true
    }

    func makeImage() -> LoomPixelImage? {
        var b: [UInt8] = [0]; b.reserveCapacity(18 + ops.count + images.reduce(0) { $0 + 16 + $1.pixels.count })
        Self.int(UInt32(width), into: &b); Self.int(UInt32(height), into: &b); b.append(packedRows ? 1 : 0); Self.int(UInt32(images.count), into: &b)
        for g in images { Self.grid(g, into: &b) }
        Self.int(opCount, into: &b); b.append(contentsOf: ops)
        guard let bytes = Self.render(b) else { return nil }
        var r = LoomRustReader(bytes)
        guard r.flag() == true, let w = r.count(), let h = r.count(), let stride = r.count(), let n = r.count(), let pixels = r.take(n) else { return nil }
        return LoomPixelGrid(width: w, height: h, bytesPerRow: stride, pixels: pixels).image
    }
}
#endif

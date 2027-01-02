import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomGeometry

extension Affine {
    init(_ t: CGAffineTransform) {
        self.init(a: Double(t.a), b: Double(t.b), c: Double(t.c), d: Double(t.d), tx: Double(t.tx), ty: Double(t.ty))
    }
}

extension LoomVector {
    func pixels(width: Int, height: Int, current: Ink) -> [UInt8]? {
        guard (1...4096).contains(width), (1...4096).contains(height), size.width > 0, size.height > 0 else { return nil }
        let inside = Affine(fit).then(.scale(Double(width) / size.width, Double(height) / size.height))
        let placement = LoomVectorPlacement(sx: inside.a, sy: inside.d, tx: inside.tx, ty: inside.ty, plate: .init(), radius: 0, color: 0)
        let bytes = encoded()
        return try? loom_picture_vector(width, height, current.packed, .max, placement, bytes, bytes.count).bytes()
    }
}

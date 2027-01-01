import CLoomBridge
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

struct Turn {
    var sx = 1.0, sy = 1.0, angle = 0.0, x = 0.0, y = 0.0
    var spin = LoomRotation3D()
    var matrix: LoomTransform3D?
    let anchor: CGPoint

    init(_ e: Element) {
        let s = e.style
        sx = Double(s.scale * s.scaleX) * (s.flipsForRightToLeft ? -1 : 1)
        sy = Double(s.scale * s.scaleY)
        angle = Double(s.rotation)
        x = Double(s.offsetX)
        y = Double(s.offsetY)
        if !s.rotation3D.isNull, let rotation = LoomRotation3D(s.rotation3D) { spin = rotation }
        if !s.transform.isNull { matrix = LoomTransform3D(e) }
        anchor = s.transformAnchor
    }

    func pose(_ frame: CGRect) -> Affine {
        let place = Affine.translation(Double(frame.minX), Double(frame.minY))
        guard matrix != nil || sx != 1 || sy != 1 || angle != 0 || x != 0 || y != 0 || !spin.isZero else { return place }
        let w = Double(frame.width * anchor.x), h = Double(frame.height * anchor.y)
        var pose = Affine.translation(-w, -h)
        if let matrix {
            pose = pose.then(matrix.flat(spin, size: frame.size, anchor: anchor))
        } else if !spin.isZero {
            pose = pose.then(Affine(flat: spin.transform.flattened(around: CGPoint(x: frame.width * (0.5 - anchor.x), y: frame.height * (0.5 - anchor.y)))))
        }
        return pose.then(.rotation(angle * .pi / 180)).then(.scale(sx, sy)).then(.translation(w + x, h + y)).then(place)
    }

    var isDeep: Bool { matrix != nil || !spin.isZero }

    var isTilted: Bool {
        guard isDeep else { return false }
        let m = matrix?.turned(by: spin) ?? spin.transform
        return m.m14 != 0 || m.m24 != 0 || m.m44 <= 0
    }
}

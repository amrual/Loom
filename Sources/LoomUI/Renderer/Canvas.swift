import CLoomHost
import Foundation

public struct Radii: Equatable {
    var tl = 0.0, tr = 0.0, br = 0.0, bl = 0.0
    var isSmooth = false

    init() {}

    init(_ all: Double, isSmooth: Bool = false) {
        (tl, tr, br, bl) = (all, all, all, all)
        self.isSmooth = isSmooth
    }
}

public struct Canvas {
    public static var empty: Canvas { Canvas() }

    var t = Affine()
    var alpha = 1.0

    func fill(_ rect: CGRect, _ ink: Ink?) {
        guard rect.width > 0, rect.height > 0, alpha > 0, let ink else { return }
        let area = t.bounds(rect)
        guard area.width > 0, area.height > 0 else { return }
        loom_quad(Float(area.minX), Float(area.minY), Float(area.width), Float(area.height), 0, 0, 0, 0, ink.faded(alpha).packed, 0, 0)
    }
}

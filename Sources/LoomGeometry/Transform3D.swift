import Foundation

public struct LoomTransform3D: Equatable, Sendable {
    public var m11: CGFloat, m12: CGFloat, m13: CGFloat, m14: CGFloat
    public var m21: CGFloat, m22: CGFloat, m23: CGFloat, m24: CGFloat
    public var m31: CGFloat, m32: CGFloat, m33: CGFloat, m34: CGFloat
    public var m41: CGFloat, m42: CGFloat, m43: CGFloat, m44: CGFloat

    public init(
        m11: CGFloat, m12: CGFloat, m13: CGFloat, m14: CGFloat,
        m21: CGFloat, m22: CGFloat, m23: CGFloat, m24: CGFloat,
        m31: CGFloat, m32: CGFloat, m33: CGFloat, m34: CGFloat,
        m41: CGFloat, m42: CGFloat, m43: CGFloat, m44: CGFloat
    ) {
        self.m11 = m11; self.m12 = m12; self.m13 = m13; self.m14 = m14
        self.m21 = m21; self.m22 = m22; self.m23 = m23; self.m24 = m24
        self.m31 = m31; self.m32 = m32; self.m33 = m33; self.m34 = m34
        self.m41 = m41; self.m42 = m42; self.m43 = m43; self.m44 = m44
    }

    public init() {
        self.init(m11: 1, m12: 0, m13: 0, m14: 0, m21: 0, m22: 1, m23: 0, m24: 0, m31: 0, m32: 0, m33: 1, m34: 0, m41: 0, m42: 0, m43: 0, m44: 1)
    }

    public static let identity = LoomTransform3D()
    public var isIdentity: Bool { self == .identity }

    public init(affine m: LoomTransform) {
        self.init(m11: m.a, m12: m.b, m13: 0, m14: 0, m21: m.c, m22: m.d, m23: 0, m24: 0, m31: 0, m32: 0, m33: 1, m34: 0, m41: m.tx, m42: m.ty, m43: 0, m44: 1)
    }

    public init(rotationAngle angle: CGFloat, x: CGFloat, y: CGFloat, z: CGFloat) {
        guard x.isFinite, y.isFinite, z.isFinite else { self.init(); return }
        let scale = max(abs(x), max(abs(y), abs(z)))
        guard scale != 0 else { self.init(); return }
        let ux = x / scale, uy = y / scale, uz = z / scale, length = (ux * ux + uy * uy + uz * uz).squareRoot()
        let nx = ux / length, ny = uy / length, nz = uz / length, s = sin(angle), c = cos(angle), r = 1 - c
        self.init(m11: nx * nx * r + c, m12: nx * ny * r + nz * s, m13: nx * nz * r - ny * s, m14: 0,
                  m21: nx * ny * r - nz * s, m22: ny * ny * r + c, m23: ny * nz * r + nx * s, m24: 0,
                  m31: nx * nz * r + ny * s, m32: ny * nz * r - nx * s, m33: nz * nz * r + c, m34: 0,
                  m41: 0, m42: 0, m43: 0, m44: 1)
    }

    public func concatenating(_ b: LoomTransform3D) -> LoomTransform3D {
        func dot(_ a1: CGFloat, _ a2: CGFloat, _ a3: CGFloat, _ a4: CGFloat, _ b1: CGFloat, _ b2: CGFloat, _ b3: CGFloat, _ b4: CGFloat) -> CGFloat { a1 * b1 + a2 * b2 + a3 * b3 + a4 * b4 }
        return LoomTransform3D(
            m11: dot(m11, m12, m13, m14, b.m11, b.m21, b.m31, b.m41), m12: dot(m11, m12, m13, m14, b.m12, b.m22, b.m32, b.m42), m13: dot(m11, m12, m13, m14, b.m13, b.m23, b.m33, b.m43), m14: dot(m11, m12, m13, m14, b.m14, b.m24, b.m34, b.m44),
            m21: dot(m21, m22, m23, m24, b.m11, b.m21, b.m31, b.m41), m22: dot(m21, m22, m23, m24, b.m12, b.m22, b.m32, b.m42), m23: dot(m21, m22, m23, m24, b.m13, b.m23, b.m33, b.m43), m24: dot(m21, m22, m23, m24, b.m14, b.m24, b.m34, b.m44),
            m31: dot(m31, m32, m33, m34, b.m11, b.m21, b.m31, b.m41), m32: dot(m31, m32, m33, m34, b.m12, b.m22, b.m32, b.m42), m33: dot(m31, m32, m33, m34, b.m13, b.m23, b.m33, b.m43), m34: dot(m31, m32, m33, m34, b.m14, b.m24, b.m34, b.m44),
            m41: dot(m41, m42, m43, m44, b.m11, b.m21, b.m31, b.m41), m42: dot(m41, m42, m43, m44, b.m12, b.m22, b.m32, b.m42), m43: dot(m41, m42, m43, m44, b.m13, b.m23, b.m33, b.m43), m44: dot(m41, m42, m43, m44, b.m14, b.m24, b.m34, b.m44))
    }

    public func translatedBy(x: CGFloat, y: CGFloat, z: CGFloat) -> LoomTransform3D {
        LoomTransform3D(m11: m11, m12: m12, m13: m13, m14: m14, m21: m21, m22: m22, m23: m23, m24: m24, m31: m31, m32: m32, m33: m33, m34: m34,
                        m41: m41 + (x * m11 + y * m21 + z * m31), m42: m42 + (x * m12 + y * m22 + z * m32), m43: m43 + (x * m13 + y * m23 + z * m33), m44: m44 + (x * m14 + y * m24 + z * m34))
    }

    public func scaledBy(x: CGFloat, y: CGFloat, z: CGFloat) -> LoomTransform3D {
        LoomTransform3D(m11: m11 * x, m12: m12 * x, m13: m13 * x, m14: m14 * x, m21: m21 * y, m22: m22 * y, m23: m23 * y, m24: m24 * y,
                        m31: m31 * z, m32: m32 * z, m33: m33 * z, m34: m34 * z, m41: m41, m42: m42, m43: m43, m44: m44)
    }

    public func rotatedBy(angle: CGFloat, x: CGFloat, y: CGFloat, z: CGFloat) -> LoomTransform3D {
        LoomTransform3D(rotationAngle: angle, x: x, y: y, z: z).concatenating(self)
    }
}

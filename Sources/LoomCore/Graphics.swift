import Foundation
import LoomGeometry
#if canImport(CoreGraphics)

public typealias LoomColor = CGColor
public typealias LoomColorSpace = CGColorSpace

public extension LoomColor {
    private static let sRGBSpace = CGColorSpace(name: CGColorSpace.sRGB)

    static func attribute(_ value: Any?) -> LoomColor? {
        guard let value, CFGetTypeID(value as CFTypeRef) == typeID else { return nil }
        return (value as! LoomColor)
    }

    var srgbComponents: SIMD4<Double>? {
        let resolved = colorSpace?.name == CGColorSpace.sRGB ? self : Self.sRGBSpace.flatMap { converted(to: $0, intent: .defaultIntent, options: nil) } ?? self
        guard let parts = resolved.components else { return nil }
        switch parts.count {
        case 4: return SIMD4(Double(parts[0]), Double(parts[1]), Double(parts[2]), Double(parts[3]))
        case 2: return SIMD4(Double(parts[0]), Double(parts[0]), Double(parts[0]), Double(parts[1]))
        default: return nil
        }
    }
}
#else
public final class LoomColor: LoomAttributeValue {
    public let red: CGFloat
    public let green: CGFloat
    public let blue: CGFloat
    public let alpha: CGFloat

    public init(red: CGFloat, green: CGFloat, blue: CGFloat, alpha: CGFloat = 1) {
        self.red = red
        self.green = green
        self.blue = blue
        self.alpha = alpha
        super.init()
    }

    public convenience init(gray: CGFloat, alpha: CGFloat) {
        let level = CGFloat(ColorRef.sRGBGray(Double(gray)))
        self.init(red: level, green: level, blue: level, alpha: alpha)
    }

    public static let black = LoomColor(red: 0, green: 0, blue: 0)
    public static let white = LoomColor(red: 1, green: 1, blue: 1)
    public static let clear = LoomColor(red: 0, green: 0, blue: 0, alpha: 0)
    public static func attribute(_ value: Any?) -> LoomColor? { value as? LoomColor }

    public var numberOfComponents: Int { 4 }
    public var components: [CGFloat]? { [red, green, blue, alpha] }
    public var srgbComponents: SIMD4<Double>? { SIMD4(Double(red), Double(green), Double(blue), Double(alpha)) }
    public func copy(alpha: CGFloat) -> LoomColor? { LoomColor(red: red, green: green, blue: blue, alpha: alpha) }

    public override func isEqual(_ object: Any?) -> Bool {
        guard let other = object as? LoomColor else { return false }
        return red == other.red && green == other.green && blue == other.blue && alpha == other.alpha
    }

    public override var hash: Int { [red, green, blue, alpha].hashValue }
}

public final class LoomColorSpace: Hashable {
    public static let sRGB = "kCGColorSpaceSRGB"
    public let name: String

    public init?(name: String) { self.name = name }

    public static func == (lhs: LoomColorSpace, rhs: LoomColorSpace) -> Bool { lhs.name == rhs.name }

    public func hash(into hasher: inout Hasher) { hasher.combine(name) }
}
#endif

extension LoomColor {
    #if canImport(AppKit) || !canImport(CoreGraphics)
    static var fallbackInk: LoomColor { .black }
    #else
    static let fallbackInk = LoomColor(srgbRed: 0, green: 0, blue: 0, alpha: 1)
    #endif
}

public extension LoomColor {
    package static func loomRGB(_ hex: UInt32, _ alpha: CGFloat = 1) -> LoomColor {
        loomSRGB(red: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255, blue: CGFloat(hex & 0xff) / 255, alpha: alpha)
    }

    static func loomSRGB(red: CGFloat, green: CGFloat, blue: CGFloat, alpha: CGFloat) -> LoomColor {
        #if canImport(CoreGraphics)
        if #available(macOS 10.15, *) { return LoomColor(srgbRed: red, green: green, blue: blue, alpha: alpha) }
        if let space = LoomColorSpace(name: LoomColorSpace.sRGB), let color = LoomColor(colorSpace: space, components: [red, green, blue, alpha]) {
            return color
        }
        #endif
        return LoomColor(red: red, green: green, blue: blue, alpha: alpha)
    }

    package static func loomSRGB(_ c: SIMD4<Double>) -> LoomColor {
        loomSRGB(red: CGFloat(c.x), green: CGFloat(c.y), blue: CGFloat(c.z), alpha: CGFloat(c.w))
    }
}

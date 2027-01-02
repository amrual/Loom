public struct LoomHSBColor: Equatable {
    public let hue: Double
    public let saturation: Double
    public let brightness: Double

    public init(hue: Double, saturation: Double, brightness: Double) {
        self.hue = hue
        self.saturation = saturation
        self.brightness = brightness
    }

    public init(red: Double, green: Double, blue: Double) {
        let c = ColorRef.doubles(["rgbToHsb", .double(red), .double(green), .double(blue)], count: 3)
        self.init(hue: c[0], saturation: c[1], brightness: c[2])
    }

    public var rgb: (red: Double, green: Double, blue: Double) {
        let c = ColorRef.doubles(["hsbToRgb", .double(hue), .double(saturation), .double(brightness)], count: 3)
        return (c[0], c[1], c[2])
    }
}

extension ColorRef {
    static func doubles(_ args: [Value], count: Int) -> [Double] {
        guard let bytes = answer(args) else { return [Double](repeating: 0, count: count) }
        var reader = LoomRustReader(bytes)
        return (0 ..< count).map { _ in reader.double() ?? 0 }
    }

    private static func blend4(_ op: String, _ a: SIMD4<Double>, _ b: SIMD4<Double>, _ t: Double) -> SIMD4<Double> {
        let c = doubles([.string(op), .double(a.x), .double(a.y), .double(a.z), .double(a.w), .double(b.x), .double(b.y), .double(b.z), .double(b.w), .double(t)], count: 4)
        return SIMD4(c[0], c[1], c[2], c[3])
    }

    static func sRGBGray(_ gray: Double) -> Double { doubles(["srgbGray", .double(gray)], count: 1)[0] }
    public static func blendedComponents(_ from: SIMD4<Double>, _ to: SIMD4<Double>, _ t: Double) -> SIMD4<Double> { blend4("blendRGB", from, to, t) }
    public static func blendedHSBComponents(_ from: SIMD4<Double>, _ to: SIMD4<Double>, _ t: Double) -> SIMD4<Double> { blend4("blendHSB", from, to, t) }
    public static func mixedHSBComponents(_ a: SIMD4<Double>, _ b: SIMD4<Double>, _ t: Double) -> SIMD4<Double> { blend4("mixHSB", a, b, t) }

    public static func shadedToken(_ token: String) -> (base: String, factor: Double)? {
        if token.hasSuffix(".darker") { return (String(token.dropLast(7)), 1 - shadeAmount) }
        if token.hasSuffix(".lighter") { return (String(token.dropLast(8)), 1 + shadeAmount) }
        return nil
    }

    public static func tokenOverrides(in layers: [Value?]) -> [(token: String, color: ColorRef)] {
        var overrides: [(token: String, color: ColorRef)] = []
        for case let .record(tokens)? in layers {
            for (token, value) in tokens {
                if let text = value.asString, let color = ColorRef(string: text) { overrides.append((token, color)) }
            }
        }
        return overrides
    }
}

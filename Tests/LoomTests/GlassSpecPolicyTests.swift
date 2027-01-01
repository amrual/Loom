import LoomCore
import XCTest

final class GlassSpecPolicyTests: XCTestCase {
    private func spec(_ value: Value, cornerRadius: CGFloat = 0, darkTheme: Bool = false, lightness: CGFloat = 1) -> LoomGlassSpecPolicy {
        LoomGlassSpecPolicy(value, cornerRadius: cornerRadius, darkTheme: darkTheme, backgroundLightness: lightness)
    }

    func testSpecAndTint() {
        let custom = spec(["appearance": "chrome", "customTint": true, "tint": "card", "tintAlpha": 0.6, "shadow": false, "border": .null, "forceBlur": true],
                          lightness: LoomGlassSpecPolicy.lightness([1, 0, 0]))
        XCTAssertEqual(custom.appearance, "dark")
        XCTAssertEqual(custom.radius, 16)
        XCTAssertTrue(custom.customTint && custom.border && custom.forceBlur)
        XCTAssertFalse(custom.shadow)
        XCTAssertEqual(custom.tintAlpha, 0.6)
        XCTAssertNil(custom.colorAlpha)
        let plain = spec(["radius": 4, "cornerRadius": 5, "appearance": "chrome", "tint": "card", "tintAlpha": 0.7], cornerRadius: 6, lightness: 0.5)
        XCTAssertEqual(plain.appearance, "light")
        XCTAssertEqual(plain.radius, 4)
        XCTAssertEqual(plain.colorAlpha, 0.7)
        XCTAssertEqual(plain.tintAlpha, 0.3)
        XCTAssertEqual(LoomGlassSpecPolicy.glassTint([-1, 0.5, 2]), .srgb(0, 0.5, 1, 1))
        XCTAssertEqual(LoomGlassSpecPolicy.glassTint([1, 0, 0, 0.2]), .srgb(1, 0, 0, 0.2))
        XCTAssertEqual(LoomGlassSpecPolicy.glassTint("card"), .themed(.token("card"), defaultToken: "card"))
    }

    func testChromeFollowsTheBackgroundAndTheRestTheTheme() {
        for theme in [true, false] {
            XCTAssertTrue(spec(["appearance": "dark"], darkTheme: theme).dark)
            XCTAssertFalse(spec(["appearance": "light"], darkTheme: theme, lightness: 0).dark)
            XCTAssertTrue(spec(["appearance": "chrome"], darkTheme: theme, lightness: 0.49).dark)
            XCTAssertFalse(spec(["appearance": "chrome"], darkTheme: theme, lightness: 0.5).dark)
            for named in [["appearance": "auto"], ["material": "glass"], "glass", .null] as [Value] {
                XCTAssertEqual(spec(named, darkTheme: theme, lightness: theme ? 1 : 0).dark, theme)
                XCTAssertNil(spec(named, darkTheme: theme).appearance)
            }
        }
    }

    func testTheRadiusComesFromTheBackdropThenTheElement() {
        XCTAssertEqual(spec(["radius": 4, "cornerRadius": 5], cornerRadius: 6).radius, 4)
        XCTAssertEqual(spec(["cornerRadius": 5], cornerRadius: 6).radius, 5)
        XCTAssertEqual(spec(["radius": 0], cornerRadius: 6).radius, 0)
        XCTAssertEqual(spec(["radius": "round", "cornerRadius": 5]).radius, 5)
        XCTAssertEqual(spec(["material": "glass"], cornerRadius: 6).radius, 6)
        XCTAssertEqual(spec(.null).radius, 16)
        XCTAssertEqual(spec(.null, cornerRadius: 5).radius, 5)
    }

    func testNumbersThatAreNotNumbersCountAsMissing() {
        let missing = spec(["radius": .double(.nan), "cornerRadius": 8, "tintAlpha": .double(.nan)], cornerRadius: 5)
        XCTAssertEqual(missing.radius, 8)
        XCTAssertEqual(missing.tintAlpha, 0.3)
        XCTAssertNil(spec(["tint": "card", "tintAlpha": .double(.nan)]).colorAlpha)
        XCTAssertEqual(LoomGlassSpecPolicy.glassTint([.double(.nan), 1, 0]), .srgb(0, 1, 0, 1))
    }

    func testTheStrengthStaysBetweenNoneAndFull() {
        for (given, kept) in [(-1, 0), (0, 0), (0.4, 0.4), (1, 1), (9, 1)] as [(Double, CGFloat)] {
            XCTAssertEqual(spec(["tintAlpha": .double(given)]).tintAlpha, kept)
            XCTAssertEqual(spec(["tint": .null, "tintAlpha": .double(given)]).tintAlpha, kept)
            XCTAssertEqual(spec(["tint": "card", "tintAlpha": .double(given)]).colorAlpha, kept)
        }
    }
}

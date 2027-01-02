import Dispatch
import LoomGeometry
import XCTest
@testable import LoomCore

final class ThemeColorsTests: XCTestCase {
    func testColorTransformsKeepPrecisionAndLiteralTokens() {
        DispatchQueue.concurrentPerform(iterations: 200) { i in
            let name = ["aK", "aK", "aé", "ae\u{301}"][i % 4]
            XCTAssertEqual(ColorRef(string: name).map { Array($0.string.utf8) }, Array(name.utf8))
            XCTAssertEqual(ColorRef.operand("clear"), .rgba(0))
            XCTAssertNil(ColorRef(string: "clear"))
        }
        XCTAssertEqual(ColorRef(string: "accent@1"), .token("accent"))
        XCTAssertEqual(ColorRef(string: "a+b~0"), .token("a"))
        XCTAssertEqual(ColorRef(string: "a+b~1"), .token("b"))
        XCTAssertEqual(ColorRef(string: "🌿@1"), .token("🌿"))
        XCTAssertEqual(ColorRef.rgba(0x0011220a).string, "#0011220a")
        let fraction = 0.123456789012345
        let base = ColorRef.token("a+b")
        let pair = ColorRef.themed(base, .token("none"))
        XCTAssertEqual(ColorRef.withAlpha(pair, fraction), .themed(.fixed(base, fraction), .fixed(.token("none"), fraction)))
        XCTAssertEqual(ColorRef.mixedGenericRGB(base, .rgba(0), fraction, hsb: true), .mixHSB(base, .rgba(0), fraction))
        XCTAssertEqual(ColorRef.hsl(.nan, .infinity, 50), 0x808080ff)
        XCTAssertEqual(ColorRef.hsl(-120, 100, 50, 0.5), 0x0000ff80)
        XCTAssertNil(ColorRef.withAlpha(.token("a"), .infinity))
    }

    func testAColourKeepsItsBytes() {
        for value: UInt32 in [0, 0x0102_0304, 0x7f80_81fe, 0xffff_ffff] { XCTAssertEqual(ColorRef.packed(ColorRef.components(value)), value) }
        XCTAssertEqual(ColorRef.packed([-1, 0.5, 2, 1]), 0x0080_ffff)
    }

    func testTokenOverridesKeepTheLayerOrderAndSkipWhatIsNoColour() {
        let tokens = Value.record(LoomRecord(["accent": .string("red"), "broken": .string("nope@"), "gone": .string("clear"), "size": .int(4)]))
        let state = Value.record(LoomRecord(["accent": .string("#00ff00")]))
        let overrides = ColorRef.tokenOverrides(in: [tokens, nil, .null, .string("accent"), state])
        XCTAssertEqual(overrides.map { $0.token }, ["accent", "accent"])
        XCTAssertEqual(overrides.map { $0.color }, [.token("red"), .rgba(0x00ff_00ff)])
        XCTAssertTrue(ColorRef.tokenOverrides(in: [nil, .record(LoomRecord())]).isEmpty)
    }

    func testHexRGBARecordFieldsLibraryEnumsAndTextMeasureBuilders() throws {
        XCTAssertEqual(ColorRef.hexRGBA("#112233"), 0x1122_33ff)
        XCTAssertEqual(ColorRef.hexRGBA("#11223380"), 0x1122_3380)
        for bad in ["#123", "#12345", "112233", "#11223g", ""] { XCTAssertNil(ColorRef.hexRGBA(bad), bad) }

        let fields = try LoomRecordFields(.record(["name": "chat", "count": 3, "flag": true, "null": .null, "items": ["a", "b"]]))
        XCTAssertEqual(try fields.text("name"), "chat")
        XCTAssertEqual(try LoomRecordFields.integer(fields.value("count")), 3)
        XCTAssertEqual(try LoomRecordFields.flag(fields.value("flag")), true)
        XCTAssertNil(try fields.optionalText("null"))
        XCTAssertNil(try fields.optionalText("missing"))
        XCTAssertEqual(try fields.optionalTexts("items"), ["a", "b"])
        XCTAssertThrowsError(try LoomRecordFields.integer(fields.value("name")))
        XCTAssertThrowsError(try LoomRecordFields.flag(fields.value("count")))

        for kind in LoomFunction.Kind.allCases { XCTAssertEqual(LoomFunction.Kind(named: kind.name), kind) }
        for access in LoomAccess.allCases { XCTAssertEqual(LoomAccess(named: access.name), access) }
        for sensitivity in LoomSensitivity.allCases { XCTAssertEqual(LoomSensitivity(named: "\(sensitivity)"), sensitivity) }
        XCTAssertNil(LoomFunction.Kind(named: "verb"))
        XCTAssertNil(LoomAccess(named: "root"))
        XCTAssertNil(LoomSensitivity(named: "unknown"))

        XCTAssertEqual(LoomTextMeasure.rectValue(CGRect(x: 1, y: -2, width: 3, height: 4)), [1.0, -2.0, 3.0, 4.0])
        for bad in [nil, CGRect.null, CGRect(x: 0, y: 0, width: 0, height: 4), CGRect(x: CGFloat.nan, y: 0, width: 2, height: 2), CGRect(x: 0, y: 0, width: CGFloat.infinity, height: 2)] as [CGRect?] {
            XCTAssertEqual(LoomTextMeasure.rectValue(bad), .null)
        }
        XCTAssertEqual(LoomTextMeasure.frameValue(y: 13, width: 10.2, height: 16, line: 0, lineLimit: 1, startsRightToLeft: false, containsRightToLeft: true),
                       .record(["y": 13.0, "width": 11.0, "height": 16.0, "rtl": true]))
        XCTAssertEqual(LoomTextMeasure.fontMetricsValue(ascender: 12, descender: -3, leading: 0, capHeight: 9, xHeight: 6),
                       .record(["ascender": 12.0, "descender": -3.0, "leading": 0.0, "capHeight": 9.0, "xHeight": 6.0]))
    }
}

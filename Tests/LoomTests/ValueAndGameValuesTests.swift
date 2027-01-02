import XCTest
@testable import LoomCore

final class ValueAndGameValuesTests: XCTestCase {
    func testWholeDoublesPrintWithoutAFractionUpToTheIntegerRange() {
        XCTAssertEqual(Value.double(999_999_500_000_000).text, "999999500000000")
        XCTAssertEqual(Value.double(1_000_000_500_000_000).text, "1000000500000000")
        XCTAssertEqual(Value.double(-1_500_000_500_000_000).text, "-1500000500000000")
        XCTAssertEqual(Value.double(12_000_000_500_000_000).text, "12000000500000000")
        XCTAssertEqual(Value.double(9_007_199_254_740_992).text, "9007199254740992")
        XCTAssertEqual(Value.double(1e18).text, "1000000000000000000")
        XCTAssertEqual(Value.double(1e19).text, "1e+19")
        XCTAssertEqual(Value.double(-1e19).text, "-1e+19")
        XCTAssertEqual(Value.double(1.5).text, "1.5")
        XCTAssertEqual(Value.double(40).text, "40")
    }

    func testValueAsDoubleCoversNumericBoolStringAndNonFiniteCases() {
        XCTAssertEqual(Value.int(42).asDouble, 42.0)
        XCTAssertEqual(Value.double(-3.5).asDouble, -3.5)
        XCTAssertEqual(Value.bool(true).asDouble, 1.0)
        XCTAssertEqual(Value.bool(false).asDouble, 0.0)
        XCTAssertEqual(Value.string("12.25").asDouble, 12.25)
        XCTAssertNil(Value.string("abc").asDouble)
        XCTAssertNil(Value.null.asDouble)
        XCTAssertNil(Value.list([]).asDouble)
        XCTAssertNil(Value.record([:]).asDouble)
        XCTAssertEqual(Value.double(.nan).asDouble?.isNaN, true)
        XCTAssertEqual(Value.double(.infinity).asDouble, .infinity)
        XCTAssertEqual(Value.double(-.infinity).asDouble, -.infinity)
        XCTAssertEqual(Value.string("nan").asDouble?.isNaN, true)
        XCTAssertEqual(Value.string("inf").asDouble, .infinity)
    }

    func testClampedFloatHandlesNonfiniteAndMissingValues() {
        let values: [Value?] = [.double(2e8), .double(-2e8), .double(.nan), .double(.infinity), nil, .string("4.5")]
        XCTAssertEqual(values.map { $0?.clampedFloat(in: -1e7...1e7) ?? 7 }, [1e7, -1e7, 7, 7, 7, 4.5])
    }

    func testValueAndArrayFiniteNumericHelpers() {
        let args: [Value] = [
            .int(10),
            .double(2.5),
            .string("-5000000"),
            .bool(true),
            .double(.nan),
            .double(.infinity),
            .double(-.infinity),
            .string("invalid"),
            .null
        ]

        XCTAssertEqual(args.finiteDouble(at: 0), 10.0)
        XCTAssertEqual(args[1].asFiniteFloat, 2.5)
        XCTAssertEqual(args[2].clampedFloat(in: -1e6...1e6), -1e6)
        XCTAssertEqual(args[0].clampedFloat(in: 1...8), 8)
        XCTAssertEqual(args[3].clampedFloat(in: 2...5), 2)
        XCTAssertNil(args.finiteDouble(at: 4))
        XCTAssertNil(args[5].asFiniteFloat)
        XCTAssertNil(args[6].clampedFloat(in: -1e6...1e6))
        XCTAssertNil(args[7].asFiniteFloat)
        XCTAssertNil(args[8].asFiniteFloat)
        XCTAssertNil(args.finiteDouble(at: -1))
        XCTAssertNil(args.finiteDouble(at: args.count))
    }

    func testFiniteFloatRejectsOverflowAfterNarrowing() {
        let maximum = Double(Float.greatestFiniteMagnitude)
        let args: [Value] = [.double(maximum), .double(-maximum), .double(1e100), .double(-1e100), .string("1e100"), .string("-1e100")]
        XCTAssertEqual(args[0].asFiniteFloat, Float.greatestFiniteMagnitude)
        XCTAssertEqual(args[1].asFiniteFloat, -Float.greatestFiniteMagnitude)
        for value in args.dropFirst(2) {
            XCTAssertNotNil(value.asFiniteDouble)
            XCTAssertNil(value.asFiniteFloat)
        }
        XCTAssertEqual(args[2].clampedFloat(in: -1e6...1e6), 1e6)
        XCTAssertEqual(args[3].clampedFloat(in: -1e6...1e6), -1e6)
    }
}

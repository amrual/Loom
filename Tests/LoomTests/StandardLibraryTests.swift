import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class StandardLibraryTests: XCTestCase {
    private final class FixedEnvironment: LoomEnvironment {
        let loomLocale: Locale
        let loomTimeZone: TimeZone

        init(locale: String, timeZoneSeconds: Int) {
            loomLocale = Locale(identifier: locale)
            loomTimeZone = TimeZone(secondsFromGMT: timeZoneSeconds) ?? .current
        }

        func localized(_ key: String) -> String { key }
    }

    private func eval(_ expression: String, env: LoomEnvironment? = nil) throws -> Value {
        let doc = try LoomCompiler.compile("state out = nil\non run { out = \(expression) }\nText(\"\")")
        let runtime = LoomTestPage(document: doc, environment: env)
        _ = runtime.handle("run")
        return runtime.value(of: "out") ?? .null
    }

    func testNestedColorBlendsRespectBoundsAndDelimiters() {
        let light = ColorRef.mixColors(.token("foreground"), .mixHSB(.token("accent"), .token("text"), 0.5), 0.25)
        let themed = ColorRef.themed(light, .token("dark"))
        XCTAssertEqual(ColorRef(string: themed.string), themed)
        for invalid in [
            "mix(mix(a,b,0.5),c,0.25",
            "mix(mix(a,b,0.5,c,0.25)",
            "mix(a,b,c,0.25)",
            "mix(a,b,0.25)junk",
            "mix(a,b,0.25)|c|d",
            String(repeating: "x", count: ColorRef.maxLength + 1),
            "mix(" + String(repeating: "x", count: ColorRef.maxMixedLength) + ",b,0.25)"
        ] {
            XCTAssertNil(ColorRef(string: invalid), invalid)
        }
    }

    func testFormattersKeepEveryDigitOfALargeInteger() throws {
        let doc = try LoomCompiler.compile("state n = 0\nstate out = []\non run { out = [formatNumber(n), formatCurrency(n, \"USD\")] }\nText(\"\")")
        let runtime = LoomTestPage(document: doc, environment: FixedEnvironment(locale: "en_US", timeZoneSeconds: 0))
        runtime.set("n", .int(9_007_199_254_740_993))
        _ = runtime.handle("run")
        XCTAssertEqual(runtime.value(of: "out"), .list([.string("9,007,199,254,740,993"), .string("$9,007,199,254,740,993.00")]))
    }

    func testFormatNumberAndFormatCurrency() throws {
        let en = FixedEnvironment(locale: "en_US", timeZoneSeconds: 0)
        let de = FixedEnvironment(locale: "de_DE", timeZoneSeconds: 0)

        XCTAssertEqual(try eval("formatNumber(1234567)", env: en), .string("1,234,567"))
        XCTAssertEqual(try eval("formatNumber(1234.5678)", env: en), .string("1,234.568"))
        XCTAssertEqual(try eval("formatNumber(1234.5678, 0)", env: en), .string("1,235"))
        XCTAssertEqual(try eval("formatNumber(1234.5678, 2)", env: en), .string("1,234.57"))
        XCTAssertEqual(try eval("formatNumber(1234.5678, -5)", env: en), .string("1,235"))
        XCTAssertEqual(try eval("formatNumber(0.12345678901234, 20)", env: en), .string("0.123456789012"))
        XCTAssertEqual(try eval("formatNumber(-42.5, 1)", env: de), .string("-42,5"))
        XCTAssertEqual(try eval("formatNumber(0 / 0)", env: en), .null)
        XCTAssertEqual(try eval("formatNumber(1 / 0)", env: en), .null)
        XCTAssertEqual(try eval("formatNumber(\"123\")", env: en), .string("123"))
        XCTAssertEqual(try eval("formatNumber(\"abc\")", env: en), .null)

        let expectedUSD = {
            let f = NumberFormatter()
            f.locale = en.loomLocale
            f.numberStyle = .currency
            f.currencyCode = "USD"
            return f.string(from: NSNumber(value: 19.5))!
        }()
        let expectedEUR = {
            let f = NumberFormatter()
            f.locale = de.loomLocale
            f.numberStyle = .currency
            f.currencyCode = "EUR"
            return f.string(from: NSNumber(value: 1000))!
        }()
        XCTAssertEqual(try eval("formatCurrency(19.5, \"USD\")", env: en), .string(expectedUSD))
        XCTAssertEqual(try eval("formatCurrency(1000, \"EUR\")", env: de), .string(expectedEUR))
        XCTAssertEqual(try eval("formatCurrency(10, \"usd\")", env: en), .null)
        XCTAssertEqual(try eval("formatCurrency(10, \"US\")", env: en), .null)
        XCTAssertEqual(try eval("formatCurrency(10, \"USDD\")", env: en), .null)
        XCTAssertEqual(try eval("formatCurrency(10, \"123\")", env: en), .null)
        XCTAssertEqual(try eval("formatCurrency(10)", env: en), .null)
    }

    func testFormatDateAndRelativeDate() throws {
        let enUTC = FixedEnvironment(locale: "en_US", timeZoneSeconds: 0)
        let enPlus3 = FixedEnvironment(locale: "en_US", timeZoneSeconds: 10_800)
        let timestamp = 1_700_000_000.0

        func expectedDate(_ ts: Double, style: String, env: FixedEnvironment) -> String {
            let f = DateFormatter()
            f.locale = env.loomLocale
            f.timeZone = env.loomTimeZone
            switch style {
            case "short": f.dateStyle = .short
            case "medium": f.dateStyle = .medium
            case "long": f.dateStyle = .long
            case "time": f.timeStyle = .short
            case "dateTime": f.dateStyle = .medium; f.timeStyle = .short
            case "dateTimeSeconds": f.dateStyle = .medium; f.timeStyle = .medium
            default: break
            }
            return LoomFormatters.spaced(f.string(from: Date(timeIntervalSince1970: ts)))
        }

        XCTAssertEqual(try eval("formatDate(1700000000)", env: enUTC), .string(expectedDate(timestamp, style: "medium", env: enUTC)))
        for style in ["short", "medium", "long", "time", "dateTime", "dateTimeSeconds"] {
            XCTAssertEqual(try eval("formatDate(1700000000, \"\(style)\")", env: enUTC), .string(expectedDate(timestamp, style: style, env: enUTC)), style)
            XCTAssertEqual(try eval("formatDate(1700000000, \"\(style)\")", env: enPlus3), .string(expectedDate(timestamp, style: style, env: enPlus3)), style)
        }
        XCTAssertEqual(try eval("formatDate(1700000000, \"invalid\")", env: enUTC), .null)
        XCTAssertEqual(try eval("formatDate(253402300800, \"short\")", env: enUTC), .null)
        XCTAssertEqual(try eval("formatDate(-253402300800, \"short\")", env: enUTC), .null)

        #if canImport(Darwin)
        if #available(macOS 10.15, *) {
            let rel = RelativeDateTimeFormatter()
            rel.locale = enUTC.loomLocale
            var cal = Calendar(identifier: .gregorian)
            cal.timeZone = enUTC.loomTimeZone
            rel.calendar = cal
            let past = rel.localizedString(for: Date(timeIntervalSince1970: 1_700_000_000), relativeTo: Date(timeIntervalSince1970: 1_700_003_600))
            let future = rel.localizedString(for: Date(timeIntervalSince1970: 1_700_086_400), relativeTo: Date(timeIntervalSince1970: 1_700_000_000))
            XCTAssertEqual(try eval("relativeDate(1700000000, 1700003600)", env: enUTC), .string(past))
            XCTAssertEqual(try eval("relativeDate(1700086400, 1700000000)", env: enUTC), .string(future))
        }
        #endif
        XCTAssertEqual(try eval("relativeDate(1700000000)", env: enUTC), .null)
        XCTAssertEqual(try eval("relativeDate(253402300800, 0)", env: enUTC), .null)
        XCTAssertEqual(try eval("relativeDate(0, 253402300800)", env: enUTC), .null)
    }

    func testRelativeDatesCountEveryYearInBothDirections() throws {
        guard #available(macOS 10.15, *) else { return }
        for (locale, past, future) in [("en_US", "8,029 years ago", "in 8,029 years"), ("de_DE", "vor 8.029 Jahren", "in 8.029 Jahren")] {
            let env = FixedEnvironment(locale: locale, timeZoneSeconds: 0)
            XCTAssertEqual(try eval("relativeDate(0, 253402300799)", env: env), .string(past))
            XCTAssertEqual(try eval("relativeDate(253402300799, 0)", env: env), .string(future))
        }
        XCTAssertEqual(try eval("relativeDate(-253402300799, 253402300799)", env: FixedEnvironment(locale: "en_US", timeZoneSeconds: 0)), .string("14,711 years ago"))
    }

    func testFormatFileSizeAndFormatDuration() throws {
        let en = FixedEnvironment(locale: "en_US", timeZoneSeconds: 0)
        let de = FixedEnvironment(locale: "de_DE", timeZoneSeconds: 0)

        #if canImport(Darwin)
        if #available(macOS 10.15, *) {
            func expectedSize(_ value: Double, env: FixedEnvironment) -> String {
                let units: [UnitInformationStorage] = [.bytes, .kilobytes, .megabytes, .gigabytes, .terabytes, .petabytes]
                let exponent = value >= 1 ? min(units.count - 1, Int(log10(value) / 3)) : 0
                let f = MeasurementFormatter()
                f.locale = env.loomLocale
                f.unitOptions = .providedUnit
                f.unitStyle = exponent == 0 ? .long : .medium
                f.numberFormatter.maximumFractionDigits = 1
                return f.string(from: Measurement(value: value / pow(1000, Double(exponent)), unit: units[exponent]))
            }
            for size in [0.0, 512.0, 1_500.0, 2_500_000.0, 3_400_000_000.0, 1_200_000_000_000.0, 5_000_000_000_000_000.0] {
                XCTAssertEqual(try eval("formatFileSize(\(size))", env: en), .string(expectedSize(size, env: en)))
                XCTAssertEqual(try eval("formatFileSize(\(size))", env: de), .string(expectedSize(size, env: de)))
            }
        }
        #endif
        XCTAssertEqual(try eval("formatFileSize(-1)", env: en), .null)

        #if canImport(Darwin)
        func expectedDuration(_ seconds: Double, env: FixedEnvironment) -> String {
            let f = DateComponentsFormatter()
            var cal = Calendar(identifier: .gregorian)
            cal.locale = env.loomLocale
            f.calendar = cal
            f.allowedUnits = [.day, .hour, .minute, .second]
            f.unitsStyle = .abbreviated
            f.maximumUnitCount = 2
            return f.string(from: seconds)!
        }
        for secs in [0.0, 45.0, 90.0, 3661.0, 90_061.0] {
            XCTAssertEqual(try eval("formatDuration(\(secs))", env: en), .string(expectedDuration(secs, env: en)))
            XCTAssertEqual(try eval("formatDuration(\(secs))", env: de), .string(expectedDuration(secs, env: de)))
        }
        #else
        for (secs, text) in [(0.0, "0s"), (45.0, "45s"), (90.0, "1m 30s"), (3661.0, "1h 1m"), (90_061.0, "1d 1h")] {
            XCTAssertEqual(try eval("formatDuration(\(secs))", env: en), .string(text))
        }
        #endif
        XCTAssertEqual(try eval("formatDuration(-1)", env: en), .null)
        XCTAssertEqual(try eval("formatDuration(253402300800)", env: en), .null)
    }

    func testLocalizedFormattingIsThreadSafeUnderConcurrentCalls() throws {
        let envs = [
            FixedEnvironment(locale: "en_US", timeZoneSeconds: 0),
            FixedEnvironment(locale: "de_DE", timeZoneSeconds: 3_600),
            FixedEnvironment(locale: "ja_JP", timeZoneSeconds: 32_400),
        ]
        let doc = try LoomCompiler.compile("""
        state out = []
        on run {
            out = [
                formatNumber(1234.5, 1),
                formatCurrency(99.5, "USD"),
                formatDate(1700000000, "dateTime"),
                relativeDate(1700000000, 1700003600),
                formatFileSize(2500000),
                formatDuration(3661),
                dateFormat(dateParse("2024-03-15T10:20:30.25Z"), "UTC"),
                uuid("thread-test")
            ]
        }
        Text("")
        """)
        let expected: [Value] = envs.map { env in
            let rt = LoomTestPage(document: doc, environment: env)
            _ = rt.handle("run")
            return rt.value(of: "out") ?? .null
        }
        let lock = NSLock()
        var mismatches = 0
        DispatchQueue.concurrentPerform(iterations: 6) { worker in
            for iteration in 0 ..< 40 {
                let index = (worker + iteration) % envs.count
                let rt = LoomTestPage(document: doc, environment: envs[index])
                _ = rt.handle("run")
                let actual = rt.value(of: "out") ?? .null
                if actual != expected[index] {
                    lock.lock()
                    mismatches += 1
                    lock.unlock()
                }
            }
        }
        XCTAssertEqual(mismatches, 0)
    }
}

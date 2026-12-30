import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class SystemFactsTests: XCTestCase {
    private final class System: LoomEnvironment {
        var loomLocale: Locale
        var loomTimeZone: TimeZone

        init(_ locale: String, _ zone: String = "UTC") {
            loomLocale = Locale(identifier: locale)
            loomTimeZone = TimeZone(identifier: zone) ?? .current
        }

        func localized(_ key: String) -> String { key }
    }

    private var questions: Int {
        #if DEBUG
        return LoomFormatters.questions
        #else
        return 0
        #endif
    }

    private static let row = """
    Text(formatNumber(row * 7919)); Text(formatNumber(row * 1.37, 2)); Text(formatCurrency(row * 12.5, "EUR")); Text(formatPercent(row / 7.0, 1))
    Text(formatDate(row * 86399.0 + 1600000000)); Text(formatDate(row * 40000 + 1500000000, "dMMMHm")); Text(formatDatePattern(row * 86400 + 1700000000, "EEEE, d MMMM yyyy HH:mm"))
    Text(relativeDate(row * 5000, 90000)); Text(formatFileSize(row * 1234567)); Text(formatDuration(row * 97)); Text(formatDuration(row * 977, "full"))
    Text(shortTime(row % 24, row % 60)); Text(str(dateParts(row * 100000).hour)); Text(dateFormat(["seconds": row * 90000], "Europe/Berlin"))
    Text(str(dateDayRange(["seconds": row * 90000 + 1600000000], "Europe/Berlin")[0].seconds))
    Text(format.time(row * 5000 + 1700000000)); Text(format.dateTime(row * 50000 + 1700000000)); Text(format.number(row * 1000))
    Text(str(time.dayStart(2024, row % 12 + 1, row % 28 + 1))); Text(str(time.tzOffset(row * 1000000))); Text(formatUnits(row * 12345, 2)); Text(formatCompactNumber(row * 12345))
    """

    private func page(_ environment: LoomEnvironment, _ row: String = SystemFactsTests.row, count: Int = 400) throws -> LoomLayoutSession {
        let source = "import format\nimport time\nstate rows = \(Array(0..<count))\nScrollView { List(spacing: 0) { for row in rows key row { VStack { \(row) }.frame(height: 20) } } }.frame(width: 100, height: 100)"
        return LoomLayoutSession(document: try LoomCompiler.compile(source, libraries: .standard, trust: .app), measurer: FixedMeasurer(), environment: environment, visibleRowsOnly: true)
    }

    func testAListOfFormattedRowsAsksTheSystemNothingWhileItScrolls() throws {
        for locale in ["en_US", "ru_RU", "fa_IR", "th_TH"] {
            let session = try page(System(locale, "Europe/Berlin")), size = CGSize(width: 100, height: 100)
            _ = session.layout(in: size)
            let opened = questions, list = try XCTUnwrap(session.runtime.lazyForEaches.first)
            var shown = Set<String>()
            for offset in stride(from: 0, to: 7_900, by: 80) as StrideTo<CGFloat> {
                try XCTUnwrap(list.verticalListPlace?.scroll).scrollOffset.y = offset
                _ = session.layout(in: size)
                shown.formUnion(texts(session.runtime))
            }
            XCTAssertGreaterThan(shown.count, 3_000, locale)
            XCTAssertEqual(questions - opened, 0, locale)
        }
    }

    func testALanguageAndAZoneThatChangeWhileThePageIsOpenChangeItsTexts() throws {
        let system = System("en_US", "UTC")
        let session = try page(system, "Text(formatNumber(1234567)); Text(formatDate(1700000000, \"MMMMdHm\")); Text(str(dateParts(1700000000).hour))", count: 1)
        let size = CGSize(width: 100, height: 100)
        func shown() -> [String] {
            _ = session.layout(in: size)
            return texts(session.runtime)
        }
        XCTAssertEqual(shown(), ["1,234,567", "November 14 at 22:13", "22"])
        for change in LoomFormatters.changes {
            system.loomLocale = Locale(identifier: "de_DE")
            system.loomTimeZone = TimeZone(identifier: "Asia/Tokyo")!
            NotificationCenter.default.post(name: change, object: nil)
            XCTAssertEqual(shown(), ["1.234.567", "15. November um 07:13", "7"])
            system.loomLocale = Locale(identifier: "en_US")
            system.loomTimeZone = LoomDate.utc
            session.runtime.refreshEnvironment()
            XCTAssertEqual(shown(), ["1,234,567", "November 14 at 22:13", "22"])
        }
    }

    private final class Page: LoomRuntimeDelegate {
        let session: LoomRustSession
        var refreshed = 0

        init(_ source: String) throws {
            session = LoomRustSession(document: try LoomCompiler.compile(source, libraries: .standard, trust: .app), libraries: .standard, trust: .app)
            session.delegate = self
        }

        func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) { refreshed += 1 }
        func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) {}
    }

    func testOnePairOfListenersServesThePagesThatFormat() throws {
        let formatting = try (0..<3).map { _ in try Page("state x = \"\"\non go() { x = formatNumber(5) }\nText(x)") }
        let other = try Page("import time\nstate t = 0 from time.tick(600000)\nText(\"\\(t)\")")
        other.session.activateSources()
        XCTAssertEqual((formatting + [other]).map(\.session.formats), [false, false, false, false])
        for page in formatting { XCTAssertTrue(page.session.handle("go")) }
        XCTAssertEqual((formatting + [other]).map(\.session.formats), [true, true, true, false])
        for change in LoomFormatters.changes {
            let before = (formatting + [other]).map(\.refreshed)
            NotificationCenter.default.post(name: change, object: nil)
            XCTAssertEqual(zip(formatting + [other], before).map { $0.refreshed - $1 }, [1, 1, 1, 0])
        }
        other.session.stopSources()
    }

    func testATableIsReadWhenItsFirstFunctionRunsAndOnceForAllPages() throws {
        let system = System("sw_KE", "Africa/Nairobi"), size = CGSize(width: 100, height: 100)
        let source = "state open = false\nVStack { Text(\"a\"); if open { Text(formatNumber(1234567)); Text(formatDate(1700000000, \"MMMMdHm\")) } }"
        let pages = try (0..<3).map { _ in
            LoomLayoutSession(document: try LoomCompiler.compile(source, libraries: .standard, trust: .app), measurer: FixedMeasurer(), environment: system, visibleRowsOnly: true)
        }
        func asked(_ change: () -> Void, _ laidOut: ArraySlice<LoomLayoutSession>) -> Int {
            let before = questions
            change()
            for page in laidOut { _ = page.layout(in: size) }
            return questions - before
        }
        XCTAssertEqual(asked({}, pages[...]), 0, "nothing is formatted yet")
        let first = pages.indices.map { index in asked({ pages[index].runtime.set("open", .bool(true)) }, pages[index...index]) }
        let shown = texts(pages[0].runtime)
        system.loomLocale = Locale(identifier: "cy_GB")
        system.loomTimeZone = TimeZone(identifier: "Pacific/Chatham")!
        let again = asked({ NotificationCenter.default.post(name: LoomFormatters.changes[0], object: nil) }, pages[...])
        XCTAssertNotEqual(texts(pages[0].runtime), shown)
        for page in pages { XCTAssertEqual(texts(page.runtime), texts(pages[0].runtime)) }
        let unchanged = asked({ NotificationCenter.default.post(name: LoomFormatters.changes[1], object: nil) }, pages[...])
        #if DEBUG
        XCTAssertGreaterThan(first[0], 3)
        XCTAssertEqual(Array(first.dropFirst()), [1, 1], "a page asks only which language and zone it has")
        XCTAssertEqual(again, first[0] + 2, "the tables are read again once for all pages")
        XCTAssertEqual(unchanged, 3)
        #endif
    }

    func testADayStartsWhereTheSystemStartsItOnTheDaysWhenTheClockChanges() throws {
        let standard = ProcessInfo.processInfo.environment["TZ"]
        func move(to zone: String?) {
            if let zone { setenv("TZ", zone, 1) } else { unsetenv("TZ") }
            NSTimeZone.resetSystemTimeZone()
        }
        defer { move(to: standard) }
        for name in ["Europe/Berlin", "America/New_York", "America/Sao_Paulo", "America/Havana", "Pacific/Apia", "Australia/Lord_Howe", "Africa/Casablanca", "Asia/Beirut", "Africa/Cairo", "Asia/Tehran", "America/Santiago", "Asia/Kolkata"] {
            let zone = TimeZone(identifier: name)!
            move(to: name)
            XCTAssertEqual(TimeZone.current.identifier, name)
            var calendar = Calendar(identifier: .gregorian), changes = 0
            calendar.timeZone = zone
            for day in 0..<9_000 {
                let noon = 1_104_580_800 + Double(day) * 86_400
                let isNear = zone.secondsFromGMT(for: Date(timeIntervalSince1970: noon - 172_800)) != zone.secondsFromGMT(for: Date(timeIntervalSince1970: noon + 172_800))
                guard isNear || day % 500 == 0 else { continue }
                changes += isNear ? 1 : 0
                let date = Date(timeIntervalSince1970: noon), fields = calendar.dateComponents([.year, .month, .day], from: date)
                let start = Int(calendar.startOfDay(for: date).timeIntervalSince1970)
                let asked = questions
                let found = LoomLibraries.standard.callPure("time.dayStart", [.int(fields.year!), .int(fields.month!), .int(fields.day!)])
                XCTAssertEqual(found, .int(start), "\(name) \(fields)")
                if day > 500 { XCTAssertLessThanOrEqual(questions - asked, name == "Pacific/Apia" ? 2 : 1, name) }
            }
            XCTAssertEqual(changes > 8, name != "Asia/Kolkata", name)
        }
    }

    func testTwoChangesOfTheClockWithinAWeekAreBothKnown() {
        for name in ["America/Recife", "America/Boa_Vista", "America/Noronha"] {
            let system = System("en_US", name)
            var offsets = Set<Int>()
            for time in stride(from: 970_000_000.0, to: 972_500_000, by: 10_800) {
                offsets.insert(system.loomTimeZone.secondsFromGMT(for: Date(timeIntervalSince1970: time)))
                let expected = LoomFormatters.answer(1, [.double(time), "MMM d, HH:mm", 0, 0, 0, .null, .null], system)?.first
                XCTAssertEqual(VM.call(.formatDatePattern, [.double(time), "MMM d, HH:mm"], system), expected, "\(name) \(time)")
            }
            XCTAssertEqual(offsets.count, 2, name)
        }
    }

    func testTheTextsOfThePageAreTheOnesOfTheSystem() throws {
        typealias Call = (name: String, function: Builtin, arguments: [Value], question: UInt8, asked: [Value])
        let days: [Double] = [1_711_846_800.25, 951_782_400, -86_400.5, 4_102_444_800]
        var calls: [Call] = []
        for value in [0, 0.5, -1.25, 1234.565, 1e6 / 7, -98_765.4321, 0.045, 12, 1e12 + 0.3] {
            calls.append(("number", .formatNumber, [.double(value)], 0, [.double(value), 1, .null, .null, .null]))
            for digits in [0, 1, 2, 5] {
                calls.append(("digits", .formatNumber, [.double(value), .int(digits)], 0, [.double(value), 1, .null, .null, .int(digits)]))
                calls.append(("percent", .formatPercent, [.double(value), .int(digits)], 0, [.double(value), 3, .null, .null, .int(digits)]))
            }
            for code in ["EUR", "JPY", "KWD", "RUB"] {
                calls.append(("currency", .formatCurrency, [.double(value), .string(code)], 0, [.double(value), 2, .null, .string(code), .null]))
            }
        }
        for day in days {
            for (name, look) in [("short", [1, 0]), ("medium", [2, 0]), ("long", [3, 0]), ("full", [4, 0]), ("time", [0, 1]), ("dateTime", [2, 1]), ("dateTimeSeconds", [2, 2])] {
                calls.append((name, .formatDate, [.double(day), .string(name)], 1, [.double(day), .null, .int(look[0]), .int(look[1]), 0, .null, .null]))
            }
            for source in ["yMMMd", "MMMEd", "jm", "yMMMMEEEEd", "Hms", "GyMMMd", "dMMMjm"] {
                calls.append((source, .formatDate, [.double(day), .string(source)], 1, [.double(day), .string(source), 5, 0, 0, .null, .null]))
            }
            for pattern in ["yyyy-MM-dd HH:mm:ss.SSS", "EEE d MMM ''yy 'at' h:mm a", "LLLL y, QQQ, D", "ccc cccc k K", "B h:mm", "MMMMM EEEEE G", "HH:mm XXX"] {
                calls.append((pattern, .formatDatePattern, [.double(day), .string(pattern)], 1, [.double(day), .string(pattern), 0, 0, 0, .null, .null]))
            }
            for distance in [0, 1, -59, 61, -3_600, 7_300, 86_399, -86_401, 604_800, -1_209_700, 2_678_400, -2_678_400, 31_536_000, -31_622_401, 94_694_400, 3.4e9] {
                calls.append(("relative", .relativeDate, [.double(day + distance), .double(day)], 4, [.double(day + distance), .double(day)]))
            }
        }
        for seconds in [0, 5.9, 60, 61, 3_599, 3_600, 3_605, 3_629, 45_296, 86_399, 86_400, 90_061, 2_700_000, 8_726_399, 1e8] {
            calls.append(("duration", .formatDuration, [.double(seconds)], 6, [.double(seconds), false]))
            calls.append(("full", .formatDuration, [.double(seconds), "full"], 6, [.double(seconds), true]))
        }
        for (locale, zone) in zip(["en_US", "ru_RU", "de_CH", "es_ES", "hi_IN", "ar_SA", "fa_IR", "ja_JP", "th_TH", "br_FR", "xx"], Array(repeating: ["Europe/Berlin", "Asia/Kathmandu"], count: 6).joined()) {
            let system = System(locale, zone)
            for call in calls where !call.name.contains("z") {
                let expected = LoomFormatters.answer(call.question, call.asked, system)?.first?.asString
                XCTAssertEqual(VM.call(call.function, call.arguments, system).asString, expected, "\(locale) \(zone) \(call.name) \(call.arguments)")
            }
        }
    }
}

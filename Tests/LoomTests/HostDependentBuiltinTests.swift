#if canImport(AppKit)
import AppKit
#endif
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class HostDependentBuiltinTests: XCTestCase {
    private final class ImageHost: LoomEnvironment {
        let sizes: (String) -> CGSize?
        init(_ sizes: @escaping (String) -> CGSize?) { self.sizes = sizes }
        func localized(_ key: String) -> String { key }
        func imageSize(_ name: String) -> CGSize? { sizes(name) }
    }

    private func run(_ expression: String, _ argument: Value = .null, locale: String = "en_US", zone: String = "UTC", imageSizes: ((String) -> CGSize?)? = nil) throws -> Value {
        let doc = try LoomCompiler.compile("state out = nil\non run(arg) { out = \(expression) }\nText(\"\")")
        let runtime = LoomTestPage(document: doc, environment: FixedEnvironment(locale: locale, zone: zone))
        runtime.imageSizes = imageSizes
        _ = runtime.handle("run", [argument])
        return runtime.value(of: "out") ?? .null
    }

    func testMediumDateTimeEqualsDateFormatterMediumMedium() throws {
        let locales = ["en_US", "en_GB", "ru_RU", "de_DE", "fr_FR", "ja_JP", "ar", "ko_KR", "pt_BR"]
        let zones = ["America/New_York", "Asia/Dubai", "Pacific/Auckland"]
        var seconds = 1_704_067_200
        for locale in locales {
            for zone in zones {
                let reference = referenceFormatter(locale, TimeZone(identifier: zone), date: .medium, time: .medium)
                for _ in 0 ..< 12 {
                    seconds += 2_629_800 + 3_607
                    let expected = reference.string(from: Date(timeIntervalSince1970: TimeInterval(seconds)))
                    for (style, dateStyle) in [("dateTime", DateFormatter.Style.medium), ("shortDateTime", .short), ("longDateTime", .long)] {
                        let short = referenceFormatter(locale, TimeZone(identifier: zone), date: dateStyle, time: .short)
                        XCTAssertEqual(try run("formatDate(arg, \"\(style)\")", .int(seconds), locale: locale, zone: zone), .string(short.string(from: Date(timeIntervalSince1970: TimeInterval(seconds)))), "\(style) \(locale) \(zone)")
                    }
                    XCTAssertEqual(try run("formatDate(arg, \"mediumDateTime\")", .int(seconds), locale: locale, zone: zone), .string(expected), "\(locale) \(zone)")
                    XCTAssertEqual(try run("formatDate(arg, \"mediumDateTime\", \"\(locale)\", \"\(zone)\")", .int(seconds), locale: "fr", zone: "UTC"), .string(expected), "\(locale) \(zone)")
                }
            }
        }
    }

    func testAFixedPatternAndAGregorianStyleEqualDateFormatterForEveryDayOf2024() throws {
        let zone = try XCTUnwrap(TimeZone(secondsFromGMT: 0))
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = zone
        let days = (0 ..< 366).map { 1_704_067_200 + $0 * 86_400 }
        for locale in ["en", "ru", "ar_SA", "fa", "ja", "th_TH"] {
            for (format, pattern) in [("[\"pattern\": \"MMM d\", \"calendar\": \"gregorian\"]", "MMM d"), ("[\"style\": \"medium\", \"calendar\": \"gregorian\"]", nil)] as [(String, String?)] {
                let reference = DateFormatter()
                reference.locale = Locale(identifier: locale)
                reference.calendar = calendar
                reference.timeZone = zone
                if let pattern {
                    reference.dateFormat = pattern
                } else {
                    reference.dateStyle = .medium
                    reference.timeStyle = .none
                }
                let expected = days.map { Value.string(LoomFormatters.spaced(reference.string(from: Date(timeIntervalSince1970: TimeInterval($0))))) }
                XCTAssertEqual(try run("map(arg, d => formatDate(d, \(format), \"\(locale)\", \"UTC\"))", .list(days.map { .int($0) })), .list(expected), "\(locale) \(format)")
            }
        }
        for bad in ["[\"pattern\": \"d\", \"style\": \"short\"]", "[\"style\": \"huge\"]", "[\"calendar\": \"mayan\"]", "[\"format\": \"d\"]", "[\"pattern\": \"\"]"] {
            XCTAssertEqual(try run("formatDate(0, \(bad))"), .null, bad)
        }
    }

    func testSymbolCacheValidatesNamesAndRemembersMisses() {
        var requests: [String] = []
        let supported = String(repeating: "a", count: 128)
        let cache = LoomSymbolCache { name in
            requests.append(name)
            return name == supported
        }
        for _ in 0..<2 {
            XCTAssertFalse(cache.isAvailable(""))
            XCTAssertFalse(cache.isAvailable(supported + "a"))
            XCTAssertTrue(cache.isAvailable(supported))
            XCTAssertFalse(cache.isAvailable("unknown"))
        }
        XCTAssertEqual(requests, [supported, "unknown"])
    }

    private final class SymbolHost: LoomEnvironment {
        var asked: [String] = []
        func localized(_ key: String) -> String { key }
        func drawsSymbol(_ name: String) -> Bool? {
            asked.append(name)
            return name == "star" ? true : name == "gone" ? false : nil
        }
    }

    func testAHostWithItsOwnSymbolsAnswersBeforeTheSystem() throws {
        let host = SymbolHost(), long = String(repeating: "a", count: 129)
        XCTAssertTrue(LoomSymbolAvailability.isAvailable("star", host: host))
        XCTAssertFalse(LoomSymbolAvailability.isAvailable("gone", host: host))
        XCTAssertFalse(LoomSymbolAvailability.isAvailable("", host: host))
        XCTAssertFalse(LoomSymbolAvailability.isAvailable(long, host: host))
        XCTAssertEqual(host.asked, ["star", "gone"])
        XCTAssertEqual(LoomSymbolAvailability.isAvailable("lock", host: host), LoomSymbolAvailability.isAvailable("lock"))
        let document = try LoomCompiler.compile(#"Text(symbolAvailable("star") ? "yes" : "no")"#)
        XCTAssertEqual(LoomTestPage(document: document, environment: host).root.style.text, "yes")
        XCTAssertEqual(LoomTestPage(document: document).root.style.text, LoomSymbolAvailability.isAvailable("star") ? "yes" : "no")
    }

    func testAKeyIsNamedAsTheComputerNamesIt() throws {
        #if os(macOS)
        XCTAssertEqual(try run("keyLabel(arg)", "⇧⌘F"), "⇧⌘F")
        #else
        XCTAssertEqual(try run("keyLabel(arg)", "⇧⌘F"), "Ctrl+Shift+F")
        #endif
        let doc = try LoomCompiler.compile("Text(keyLabel(\"⌘K\"))")
        XCTAssertEqual(doc.expressionCount, 1)
    }

    func testSymbolAvailableFollowsTheSystemAndIsNeverFolded() throws {
        var system = false
        #if canImport(AppKit)
        if #available(macOS 11.0, *) { system = NSImage(systemSymbolName: "lock.shield.fill", accessibilityDescription: nil) != nil }
        #endif
        XCTAssertEqual(try run("symbolAvailable(arg)", "lock.shield.fill"), .bool(system))
        XCTAssertEqual(try run("symbolAvailable(arg)", "loom.no.such.symbol"), .bool(false))
        XCTAssertEqual(try run("symbolAvailable(\"lock.shield.fill\")"), .bool(system))
        let doc = try LoomCompiler.compile("Text(symbolAvailable(\"lock.shield.fill\") ? \"shield\" : \"On\")")
        XCTAssertEqual(doc.expressionCount, 1)
        XCTAssertEqual(try LoomCompiler.compile("Text(upper(\"on\"))").expressionCount, 0)
    }

    func testImageSizeAsksTheHostAndIsNilWithoutOne() throws {
        let sizes: (String) -> CGSize? = { $0 == "icon.next" ? CGSize(width: 7, height: 12.5) : nil }
        XCTAssertEqual(try run("imageSize(\"icon.next\")", imageSizes: sizes), .list([.int(7), .double(12.5)]))
        XCTAssertEqual(try run("imageSize(arg)", "icon.unknown", imageSizes: sizes), .null)
        XCTAssertEqual(try run("imageSize(\"icon.next\")"), .null)
        let doc = try Document(data: LoomCompiler.compile("Text(\"\\(imageSize(\"icon.next\")[1] ?? 0)\")").encoded())
        let runtime = LoomTestPage(document: doc, environment: ImageHost(sizes))
        XCTAssertEqual(runtime.root.style.text, "12.5")
    }
}

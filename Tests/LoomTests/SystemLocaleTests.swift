#if !canImport(ObjectiveC)
import Foundation
@testable import LoomCore
import XCTest

final class SystemLocaleTests: XCTestCase {
    private func posix(_ environment: [String: String], _ category: SystemLocale.Category = .dates) -> String? {
        SystemLocale.posix(category, in: environment)?.identifier
    }

    func testTheFirstSetVariableNamesTheLocale() {
        XCTAssertEqual(posix(["LANG": "ru_RU.UTF-8"]), "ru-RU")
        XCTAssertEqual(posix(["LANG": "ru_RU.UTF-8"], .numbers), "ru-RU")
        let mixed = ["LANG": "en_US.UTF-8", "LC_TIME": "de_DE.UTF-8", "LC_NUMERIC": "fr_FR.UTF-8", "LC_MESSAGES": "it_IT", "LANGUAGE": "pl"]
        XCTAssertEqual(posix(mixed), "de-DE")
        XCTAssertEqual(posix(mixed, .numbers), "fr-FR")
        let all = mixed.merging(["LC_ALL": "ja_JP.UTF-8"]) { $1 }
        XCTAssertEqual(posix(all), "ja-JP")
        XCTAssertEqual(posix(all, .numbers), "ja-JP")
        XCTAssertEqual(posix(["LC_ALL": "", "LC_TIME": "", "LANG": "tr_TR"]), "tr-TR")
        XCTAssertNil(posix([:]))
        XCTAssertNil(posix(["LANGUAGE": "de", "LC_MESSAGES": "de_DE"]))
    }

    func testNamesOfTheCLibraryBecomeLocaleIdentifiers() {
        for (name, identifier) in ["de_DE.UTF-8@euro": "de-DE", "de_DE@euro": "de-DE", "sr_RS@latin": "sr-Latn-RS", "sr_RS.UTF-8@latin": "sr-Latn-RS",
                                   "uz_UZ@cyrillic": "uz-Cyrl-UZ", "tt_RU@iqtelif": "tt-Latn-RU", "ks_IN.UTF-8@devanagari": "ks-Deva-IN", "ca_ES@valencia": "ca-ES", "de": "de", "es_419": "es-419", "nds_DE": "nds-DE", "en_DK.utf8": "en-DK"] {
            XCTAssertEqual(posix(["LANG": name]), identifier, name)
        }
    }

    func testANameThatIsNoLocaleHidesTheNextVariable() {
        for name in ["C", "POSIX", "C.UTF-8", "C.utf8", "german", "../../etc", "d e", "_DE", "de_", "de__DE", "qq_DE", "/usr/lib/locale/de", ".UTF-8", "@latin", "дe_DE", "de_ДЕ", "de_D/E"] {
            XCTAssertNil(posix(["LC_ALL": name, "LANG": "ru_RU.UTF-8"]), name)
        }
    }

    func testWindowsLocaleNames() {
        for (name, identifier) in ["ru-RU": "ru-RU", "sr-Latn-RS": "sr-Latn-RS", "es-ES_tradnl": "es-ES", "de-DE_phoneb": "de-DE", "en": "en", "en-US-u-hc-h23": "en-US-u-hc-h23"] {
            XCTAssertEqual(SystemLocale.windows(name)?.identifier, identifier, name)
        }
        for name in ["", "qps-ploc", "x-custom", "ru--RU"] { XCTAssertNil(SystemLocale.windows(name), name) }
    }

    func testTheClockOfWindowsReachesTheTimes() {
        let date = Date(timeIntervalSince1970: 1_704_121_200)
        for (name, time, identifier, shown) in [
            ("en-US", "HH:mm", "en-US@hours=h23", "15:00"), ("en-US", "h:mm tt", "en-US", "3:00\u{202F}pm"),
            ("en-GB", "h:mm tt", "en-GB@hours=h12", "3:00\u{202F}pm"), ("en-GB", "H.mm", "en-GB", "15:00"),
            ("de-DE", "hh:mm tt", "de-DE@hours=h12", "3:00 nachm."), ("ja-JP", "tt h:mm", "ja-JP@hours=h12", "午後3:00"),
            ("ar-EG", "HH:mm", "ar-EG@hours=h23", "١٥:٠٠"), ("ru-RU", "h:mm tt", "ru-RU", "15:00"), ("sv-FI", "h:mm tt", "sv-FI", "15:00"),
            ("en-IN", "HH:mm", "en-IN@hours=h23", "15:00"), ("en-IN", "hh:mm tt", "en-IN", "3:00\u{202F}pm"), ("en-GB", "", "en-GB", "15:00"),
        ] {
            let locale = SystemLocale.windows(name, time: time)
            XCTAssertEqual(locale?.identifier, identifier, name + " " + time)
            let formatter = LoomFormatters.clockFormatter(includeDate: false, environment: [:], locale: locale)
            formatter.timeZone = TimeZone(secondsFromGMT: 0)
            XCTAssertEqual(formatter.string(from: date).lowercased(), shown, name + " " + time)
            guard let locale else { continue }
            let environment = FixedEnvironment(locale: locale.identifier, zone: "UTC")
            for text in [builtin("shortTime", [15, 0], environment), builtin("formatDate", [.double(date.timeIntervalSince1970), "time"], environment)] {
                XCTAssertEqual(text.asString?.lowercased(), shown.replacingOccurrences(of: "\u{202F}", with: "\u{A0}"), name + " " + time)
            }
            XCTAssertEqual(builtin("uses12HourClock", [], environment), .bool(!shown.contains("15") && !shown.contains("١٥")), name + " " + time)
        }
        for name in ["", "qps-ploc"] { XCTAssertNil(SystemLocale.windows(name, time: "HH:mm"), name) }
    }

    func testTheClockOfWindowsLeavesDatesAndNumbersAlone() {
        for (name, time) in [("en-US", "HH:mm"), ("en-GB", "h:mm tt"), ("ar-EG", "HH:mm"), ("hi-IN", "HH:mm"), ("de-CH", "h:mm tt")] {
            guard let plain = SystemLocale.windows(name), let clocked = SystemLocale.windows(name, time: time) else { return XCTFail(name) }
            XCTAssertNotEqual(clocked, plain)
            let calls: [(String, [Value])] = [("datePattern", ["MMMd"]), ("formatNumber", [1_234_567]), ("formatPercent", [0.256, 1])] + ["short", "medium", "long", "full"].map { ("formatDate", [1_719_817_500, $0]) }
            for (function, arguments) in calls {
                let shown = [clocked, plain].map { builtin(function, arguments, FixedEnvironment(locale: $0.identifier, zone: "UTC")).asString }
                XCTAssertNotNil(shown[0], "\(name) \(function)")
                XCTAssertEqual(shown[0], shown[1], "\(name) \(function)")
            }
            XCTAssertEqual(LoomFormatters.usesFahrenheit(clocked), LoomFormatters.usesFahrenheit(plain), name)
        }
    }

    func testClockTextFollowsTheLocale() {
        let date = Date(timeIntervalSince1970: 1_704_121_200)
        for (name, time) in ["ru_RU.UTF-8": "15:00", "de_DE.UTF-8": "15:00", "en_US.UTF-8": "3:00\u{202F}PM", "ar_EG.UTF-8": "٣:٠٠\u{A0}م"] {
            let formatter = LoomFormatters.clockFormatter(includeDate: false, environment: [:], locale: SystemLocale.posix(.dates, in: ["LANG": name]))
            formatter.timeZone = TimeZone(secondsFromGMT: 0)
            XCTAssertEqual(formatter.string(from: date), time, name)
        }
        let set = LoomFormatters.clockFormatter(includeDate: false, environment: ["LOOM_CLOCK_LOCALE": "en_AU"], locale: Locale(identifier: "ru_RU"))
        XCTAssertEqual(set.locale.identifier, "en_AU")
    }

    func testNumbersFollowTheLocale() {
        for (name, text) in ["ru_RU": "1\u{A0}234\u{A0}567", "de_DE": "1.234.567", "hi_IN": "12,34,567", "fa_IR": "۱٬۲۳۴٬۵۶۷"] {
            XCTAssertEqual(LoomFormatters.number(1_234_567, .decimal, locale: Locale(identifier: name)), text, name)
        }
    }

    func testChartDatesUseTheNamesAndTheOrderOfTheLocale() {
        for (name, day) in ["en_US": "Jul 1", "en_GB": "1 Jul", "de_DE": "1. Juli", "fr_FR": "1 juil.", "ru_RU": "1 июля", "ja_JP": "7月1日"] {
            XCTAssertEqual(builtin("formatDate", [1_719_817_500, "MMMd", .string(name), "UTC"], nil), .string(day), name)
        }
        for (name, point) in ["ru_RU": ",", "en_US": "."] {
            XCTAssertEqual(builtin("formatUnits", [15, 1], FixedEnvironment(locale: name, zone: "UTC")), .string("1" + point + "5"), name)
        }
    }

    func testTheProcessUsesTheSystemLocale() {
        #if os(Windows)
        XCTAssertNotEqual(SystemLocale.dates.identifier, "en_001")
        XCTAssertEqual(SystemLocale.numbers.identifier, SystemLocale.dates.identifier.split(separator: "@").first.map(String.init))
        #else
        let environment = ProcessInfo.processInfo.environment
        XCTAssertEqual(SystemLocale.dates, SystemLocale.posix(.dates, in: environment) ?? .current)
        XCTAssertEqual(SystemLocale.numbers, SystemLocale.posix(.numbers, in: environment) ?? .current)
        #endif
        if (ProcessInfo.processInfo.environment["LOOM_LOCALE"] ?? "").isEmpty {
            XCTAssertEqual(LoomEnvironmentDefaults.locale, SystemLocale.dates)
            XCTAssertEqual(LoomEnvironmentDefaults.numberLocale, SystemLocale.numbers)
            XCTAssertEqual(LoomLibraries.standard.callPure("format.number", [1_234_567]).asString, LoomFormatters.number(1_234_567, .decimal, locale: SystemLocale.numbers))
        }
        XCTAssertEqual(LoomFormatters.clockFormatter(includeDate: true, environment: [:]).locale, SystemLocale.dates)
    }
}
#endif

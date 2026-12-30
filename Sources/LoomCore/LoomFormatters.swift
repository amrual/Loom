import Foundation
import LoomBridge

public enum LoomLocaleFormatters {
    public static func temperature(_ celsius: Double) -> String {
        let locale = LoomEnvironmentDefaults.locale
        return temperature(celsius, locale: locale, fahrenheit: LoomFormatters.usesFahrenheit(locale))
    }

    static func temperature(_ celsius: Double, locale: Locale, fahrenheit: Bool) -> String {
        let degrees = (fahrenheit ? celsius * 9 / 5 + 32 : celsius).rounded(.toNearestOrEven) + 0
        return (LoomFormatters.number(NSNumber(value: degrees), .none, digits: 0, locale: locale) ?? "") + (fahrenheit ? "°F" : "°C")
    }
}

package enum LoomFormatters {
    private enum Question: UInt8 {
        case number, date, clock, template, relative, size, duration, separators, name, offsets, day, dayStart, iso, zoneName, months, figures, place, pattern, fields
    }

    private enum Key: Hashable {
        case number(Locale, UInt, String?, Int?), date(Locale, TimeZone, String?, [Int]), template(Locale, String), relative(Locale, TimeZone)
        case size(Locale), duration(Locale, Bool, Bool), separators(Locale), iso(TimeZone, Bool), locale(String), zoneFile(String), fahrenheit(Locale)
    }

    private static let lock = NSRecursiveLock()
    private static var known: [Key: Any] = [:]
    private static var identities: [AnyHashable: Int] = [:]
    private static var lastIdentity = 0
    static let changes = [NSLocale.currentLocaleDidChangeNotification, .NSSystemTimeZoneDidChange]
    #if DEBUG
    static var questions = 0
    #endif

    private static func identity(_ value: AnyHashable) -> Value {
        if let known = identities[value] { return .int(known) }
        if identities.count >= 512 { identities = [:] }
        lastIdentity += 1
        identities[value] = lastIdentity
        return .int(lastIdentity)
    }

    private static func facts(_ environment: LoomEnvironment?) -> [Value] {
        lock.lock()
        defer { lock.unlock() }
        let standard = LoomEnvironmentDefaults.locale
        let locales = [environment?.loomLocale ?? standard, standard, LoomEnvironmentDefaults.numberLocale, currentClockLocale]
        return locales.map { identity($0) } + [environment?.loomTimeZone ?? LoomEnvironmentDefaults.timeZone, .current].map { identity($0) }
    }

    private static func kept<T>(_ key: Key, _ make: () -> T) -> T {
        if let value = known[key] { return value as! T }
        if known.count >= 512 { known.removeAll(keepingCapacity: true) }
        let value = make()
        known[key] = value
        return value
    }

    static func answer(_ input: inout LoomRustReader, _ environment: LoomEnvironment?) -> [UInt8]? {
        guard let question = input.byte(), let arguments = input.values(), input.isAtEnd else { return nil }
        return answer(question, arguments, environment).map { LoomRustPacket(.list($0)).bytes }
    }

    package static func answer(_ question: UInt8, _ arguments: [Value], _ environment: LoomEnvironment? = nil) -> [Value]? {
        guard let question = Question(rawValue: question) else { return nil }
        lock.lock()
        defer { lock.unlock() }
        #if DEBUG
        questions += 1
        #endif
        return reply(question, arguments, environment) ?? [.null]
    }

    private static func reply(_ question: Question, _ arguments: [Value], _ environment: LoomEnvironment?) -> [Value]? {
        func argument(_ index: Int) -> Value { index < arguments.count ? arguments[index] : .null }
        func integer(_ index: Int) -> Int { argument(index).asInt ?? 0 }
        func text(_ made: String?) -> [Value]? { made.map { [.string($0)] } }
        func locale(_ index: Int) -> Locale? {
            switch argument(index) {
            case .null: return environment?.loomLocale ?? LoomEnvironmentDefaults.locale
            case .int: return currentClockLocale
            case let .bool(countsNumbers): return countsNumbers ? LoomEnvironmentDefaults.numberLocale : LoomEnvironmentDefaults.locale
            case let name: return name.asString.flatMap(named)
            }
        }
        func zone(_ index: Int) -> TimeZone? {
            switch argument(index) {
            case .null: return environment?.loomTimeZone ?? LoomEnvironmentDefaults.timeZone
            case .bool: return .current
            case let name: return LoomDate.zone(name)
            }
        }
        func samples(_ first: Int, _ text: (Value) -> String?) -> [Value] { arguments.dropFirst(first).map { text($0).map(Value.string) ?? .null } }
        let date = argument(0).asDouble.map(Date.init(timeIntervalSince1970:)) ?? Date()
        switch question {
        case .number:
            guard let locale = locale(2), let style = NumberFormatter.Style(rawValue: UInt(integer(1))) else { return nil }
            return text(number(exact(argument(0)), style, code: argument(3).asString, digits: argument(4).asInt, locale: locale))
        case .date:
            guard let locale = locale(5), let zone = zone(6) else { return nil }
            let own = formatterZone(zone, at: date), given = argument(1).asString
            let pattern = integer(2) == 5 ? given.map { template($0, locale: locale) } : given
            let shown = Value.string(dates(locale, own, pattern: pattern, look: (2...4).map(integer)).string(from: date))
            return own == zone ? [shown] : [shown, .bool(true)]
        case .clock:
            let shown = [argument(0)] + arguments.dropFirst(2)
            return shown.map { .string(clock($0.asDouble.map(Date.init(timeIntervalSince1970:)) ?? date, includeDate: argument(1).isTruthy)) }
        case .template: return locale(1).flatMap { text(template(argument(0).text, locale: $0)) }
        case .relative:
            guard let locale = locale(2), let zone = zone(3) else { return nil }
            if arguments.count > 4 {
                guard #available(macOS 10.15, *) else { return nil }
                return stride(from: 4, to: arguments.count - 1, by: 2).map { .string(relative(integer($0 + 1), unit: integer($0), locale: locale, timeZone: zone)) }
            }
            let reference = Date(timeIntervalSince1970: argument(1).asDouble ?? 0)
            guard #available(macOS 10.15, *) else { return text(duration(abs(date.timeIntervalSince(reference)), isFull: false, locale: locale)) }
            return text(relative(date, to: reference, locale: locale, timeZone: zone))
        case .size:
            guard let locale = locale(2) else { return nil }
            if arguments.count > 4 {
                guard #available(macOS 10.15, *) else { return nil }
                return samples(4) { size($0.asDouble ?? 0, exponent: integer(1), locale: locale) }
            }
            guard let count = argument(0).asDouble else { return nil }
            guard #available(macOS 10.15, *) else {
                return text(ByteCountFormatter.string(fromByteCount: bytes(argument(3)), countStyle: .file))
            }
            return text(size(count, exponent: integer(1), locale: locale))
        case .duration where arguments.count > 3:
            return locale(2).map { locale in samples(3) { duration($0.asDouble ?? 0, isFull: argument(1).isTruthy, locale: locale) } }
        case .duration: return locale(2).flatMap { text(duration(argument(0).asDouble ?? 0, isFull: argument(1).isTruthy, locale: $0)) }
        case .separators:
            guard let locale = locale(0) else { return nil }
            return kept(.separators(locale)) {
                let f = numbers(locale, .decimal)
                return [locale.decimalSeparator ?? ".", f.decimalSeparator ?? ".", f.groupingSeparator ?? ","].map(Value.string)
            }
        case .name:
            let code = argument(1).text
            guard let named = integer(0) == 0 ? locale(2) : argument(2).asString.map(Locale.init(identifier:)) ?? locale(2) else { return [] }
            switch integer(0) {
            case 0: return text(named.localizedString(forCurrencyCode: code))
            case 1: return text(named.localizedString(forLanguageCode: code))
            case 2: return text(named.localizedString(forRegionCode: code))
            default: return text(named.localizedString(forScriptCode: code))
            }
        case .offsets: return zone(0).map { offsets($0, integer(1), integer(2)) }
        case .day:
            guard let zone = zone(1) else { return nil }
            var calendar = Calendar(identifier: .iso8601)
            calendar.timeZone = zone
            return calendar.dateInterval(of: .day, for: date).map { [$0.start, $0.end].map { .double($0.timeIntervalSince1970) } }
        case .dayStart:
            let calendar = gregorian(.current)
            return calendar.date(from: DateComponents(year: integer(0), month: integer(1), day: integer(2))).map {
                [.int(calendar.component(.day, from: $0)), .double(calendar.startOfDay(for: $0).timeIntervalSince1970)]
            }
        case .iso: return zone(1).map { [LoomDate.format(date, in: $0)] }
        case .zoneName:
            #if canImport(Darwin)
            return nil
            #else
            guard let zone = zone(3), let locale = locale(2) else { return nil }
            return text(zoneName(integer(0), of: zone, at: Date(timeIntervalSince1970: argument(1).asDouble ?? 0), locale: locale))
            #endif
        case .figures:
            guard let locale = locale(1), let style = NumberFormatter.Style(rawValue: UInt(integer(0))) else { return nil }
            let f = numbers(locale, style, code: argument(2).asString, digits: argument(3).asInt)
            return samples(4) { f.string(from: exact($0)) }
        case .place where arguments.isEmpty: return facts(environment)
        case .place where arguments.count > 1: return zone(1).map { [identity($0)] }
        case .place: return locale(0).map { [identity($0)] }
        case .pattern:
            guard let locale = locale(4) else { return nil }
            let given = argument(0).asString
            let f = dates(locale, LoomDate.utc, pattern: integer(1) == 5 ? given.map { template($0, locale: locale) } : given, look: (1...3).map(integer))
            return [.string(f.dateFormat), .bool([.gregorian, .iso8601].contains(calendar(integer(3), locale).identifier))]
        case .fields:
            guard let locale = locale(1) else { return nil }
            let f = dates(locale, LoomDate.utc, pattern: argument(0).text, look: [0, 0, integer(2)])
            return samples(3) { f.string(from: Date(timeIntervalSince1970: $0.asDouble ?? 0)) }
        case .months:
            guard let locale = locale(1) else { return nil }
            return months(calendar(integer(0), locale), integer(2), integer(3))
        }
    }

    private static func offsets(_ zone: TimeZone, _ start: Int, _ end: Int) -> [Value] {
        func offset(_ time: Int) -> Int { zone.secondsFromGMT(for: Date(timeIntervalSince1970: Double(time))) }
        var time = start, current = offset(start), found = [Value.int(start), .int(current)], change = start
        while time < end {
            if change <= time {
                let known = zone.nextDaylightSavingTimeTransition(after: Date(timeIntervalSince1970: Double(time)))?.timeIntervalSince1970 ?? .infinity
                change = known < Double(end) ? max(time + 1, Int(known.rounded(.up))) : end
            }
            var next = min(time + 604_800, change, end)
            if offset(next) != current {
                while next - time > 1 {
                    let middle = time + (next - time) / 2
                    if offset(middle) == current { time = middle } else { next = middle }
                }
                current = offset(next)
                found += [.int(next), .int(current)]
            }
            time = next
        }
        return found
    }

    private static func calendar(_ kind: Int, _ locale: Locale) -> Calendar {
        kind == 1 ? gregorian(LoomDate.utc) : kind == 2 ? .current : locale.calendar
    }

    private static func months(_ calendar: Calendar, _ start: Int, _ end: Int) -> [Value]? {
        var calendar = calendar, time = Date(timeIntervalSince1970: Double(start) * 86_400), found: [Value] = []
        calendar.timeZone = LoomDate.utc
        let last = Date(timeIntervalSince1970: Double(end) * 86_400)
        while time < last {
            let fields = calendar.dateComponents([.era, .year, .month], from: time)
            guard fields.isLeapMonth != true, let month = calendar.dateInterval(of: .month, for: time), month.end > time else { return nil }
            found += [Int(month.start.timeIntervalSince1970 / 86_400), fields.era ?? 0, fields.year ?? 0, fields.month ?? 0].map(Value.int)
            time = month.end
        }
        return found
    }

    static func bytes(_ count: Value) -> Int64 { count.asInt.map(Int64.init) ?? .max }

    static func named(_ name: String) -> Locale? {
        kept(.locale(name)) {
            #if canImport(Darwin)
            let components = NSLocale.components(fromLocaleIdentifier: name)
            return Locale(identifier: components["numbers"] == nil ? name : NSLocale.localeIdentifier(fromComponents: components))
            #else
            guard name.lowercased().split(whereSeparator: { "-_@=".contains($0) }).contains(where: { $0 == "nu" || $0 == "numbers" }) else { return Locale(identifier: name) }
            guard let digits = Locale.Components(identifier: name).numberingSystem?.identifier else { return Locale(identifier: "und") }
            return numberingSystems.contains(digits) ? Locale(identifier: Locale.identifier(.icu, from: name)) : nil
            #endif
        }
    }

    #if !canImport(Darwin)
    private static let numberingSystems = Set(Locale.NumberingSystem.availableNumberingSystems.map(\.identifier)).union(["native", "traditional", "finance"])
    #endif

    static func usesFahrenheit(_ locale: Locale) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return kept(.fahrenheit(locale)) {
            #if canImport(ObjectiveC)
            let formatter = MeasurementFormatter()
            formatter.locale = locale
            return formatter.string(from: Measurement(value: 0, unit: UnitTemperature.fahrenheit)).contains("F")
            #else
            switch NSLocale.components(fromLocaleIdentifier: locale.identifier)["mu"]?.lowercased() {
            case "celsius": return false
            case "fahrenhe": return true
            default: break
            }
            switch Locale.Components(identifier: locale.identifier).measurementSystem {
            case .us: return true
            case .metric: return false
            default: return (locale.region ?? Locale.Language(identifier: locale.language.maximalIdentifier).region) == .unitedStates
            }
            #endif
        }
    }

    private static func exact(_ value: Value) -> NSNumber {
        guard case let .int(number) = value else { return NSNumber(value: value.asDouble ?? 0) }
        #if canImport(Darwin)
        if number.magnitude > 1 << 53 { return NSDecimalNumber(value: Int64(number)) }
        #endif
        return NSNumber(value: Int64(number))
    }

    static func number(_ value: NSNumber, _ style: NumberFormatter.Style, code: String? = nil, digits: Int? = nil, locale: Locale) -> String? {
        lock.lock()
        defer { lock.unlock() }
        return numbers(locale, style, code: code, digits: digits).string(from: value)
    }

    private static func numbers(_ locale: Locale, _ style: NumberFormatter.Style, code: String? = nil, digits: Int? = nil) -> NumberFormatter {
        kept(.number(locale, style.rawValue, code, digits)) {
            let f = NumberFormatter()
            f.locale = locale
            f.numberStyle = style
            if let code { f.currencyCode = code }
            if let digits { f.maximumFractionDigits = digits }
            applyGrouping(to: f, locale: locale)
            return f
        }
    }

    static func applyGrouping(to formatter: NumberFormatter, locale: Locale) {
        #if !canImport(ObjectiveC)
        let sample: String
        switch formatter.numberStyle {
        case .percent: sample = 1_000_000.formatted(.percent.locale(locale))
        case .currency: sample = 1_000_000.formatted(.currency(code: formatter.currencyCode ?? "USD").precision(.fractionLength(0)).locale(locale))
        default: sample = 1_000_000.formatted(.number.locale(locale))
        }
        let groups = sample.split { !$0.isNumber }
        if groups.count > 2, groups[groups.count - 2].count != 3 { formatter.secondaryGroupingSize = groups[groups.count - 2].count }
        #endif
    }

    private static func gregorian(_ zone: TimeZone) -> Calendar {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = zone
        return calendar
    }

    private static func dates(_ locale: Locale, _ zone: TimeZone, pattern: String?, look: [Int]) -> DateFormatter {
        kept(.date(locale, zone, pattern, look)) {
            let f = DateFormatter()
            f.locale = locale
            if look[2] == 1 { f.calendar = gregorian(zone) }
            if look[2] == 2 {
                f.calendar = .current
                f.calendar.timeZone = zone
            }
            f.timeZone = zone
            f.dateStyle = DateFormatter.Style(rawValue: UInt(look[0])) ?? .none
            f.timeStyle = DateFormatter.Style(rawValue: UInt(look[1])) ?? .none
            if let pattern { f.dateFormat = pattern }
            #if !canImport(Darwin)
            if pattern == nil { f.dateFormat = spaced(f.dateFormat) }
            #endif
            return f
        }
    }

    private static func template(_ template: String, locale: Locale) -> String {
        kept(.template(locale, template)) { spaced(DateFormatter.dateFormat(fromTemplate: template, options: 0, locale: locale) ?? template) }
    }

    static func spaced(_ text: String) -> String {
        #if canImport(Darwin)
        return text
        #else
        return text.replacingOccurrences(of: "\u{202F}", with: "\u{A0}")
        #endif
    }

    static func formatterZone(_ zone: TimeZone, at date: Date) -> TimeZone {
        #if canImport(Darwin)
        return zone
        #else
        #if !os(Windows)
        lock.lock()
        defer { lock.unlock() }
        if kept(.zoneFile(zone.identifier), { FileManager.default.fileExists(atPath: "/usr/share/zoneinfo/" + zone.identifier) }) { return zone }
        #endif
        return TimeZone(secondsFromGMT: zone.secondsFromGMT(for: date)) ?? LoomDate.utc
        #endif
    }

    #if !canImport(Darwin)
    static func zoneName(_ field: Int, of zone: TimeZone, at date: Date, locale: Locale) -> String {
        let format: Date.FormatString
        switch field {
        case 1: format = "\(timeZone: .specificName(.short))"
        case 2: format = "\(timeZone: .genericName(.short))"
        case 3: format = "\(timeZone: .genericName(.long))"
        case 4: format = "\(timeZone: .identifier(.short))"
        case 5: format = "\(timeZone: .identifier(.long))"
        case 6: format = "\(timeZone: .exemplarLocation)"
        case 7: format = "\(timeZone: .genericLocation)"
        default: format = "\(timeZone: .specificName(.long))"
        }
        return Date.VerbatimFormatStyle(format: format, locale: locale, timeZone: zone, calendar: Calendar(identifier: .gregorian)).format(date)
    }
    #endif

    #if canImport(ObjectiveC)
    static let clockLocale = Locale.autoupdatingCurrent
    #else
    static let clockLocale = SystemLocale.dates
    #endif

    private static var currentClockLocale: Locale {
        #if canImport(ObjectiveC)
        return clocks[0].locale == .autoupdatingCurrent ? .current : clocks[0].locale
        #else
        return clocks[0].locale
        #endif
    }

    static func clockFormatter(includeDate: Bool, environment: [String: String] = ProcessInfo.processInfo.environment, locale: Locale? = nil) -> DateFormatter {
        let f = DateFormatter()
        if let locale = environment["LOOM_CLOCK_LOCALE"], !locale.isEmpty {
            f.locale = Locale(identifier: locale)
        } else {
            f.locale = locale ?? clockLocale
        }
        f.timeZone = .autoupdatingCurrent
        f.doesRelativeDateFormatting = includeDate
        f.dateStyle = includeDate ? .medium : .none
        f.timeStyle = .short
        return f
    }

    private static let clocks = [false, true].map { clockFormatter(includeDate: $0) }

    private static func clock(_ date: Date, includeDate: Bool) -> String {
        func shown(_ formatter: DateFormatter) -> String {
            let zone = formatterZone(.current, at: date)
            if formatter.timeZone != zone { formatter.timeZone = zone }
            return spaced(formatter.string(from: date))
        }
        let text = shown(clocks[includeDate ? 1 : 0])
        #if canImport(Darwin)
        return text
        #else
        return includeDate ? namingNearDay(date, writtenAs: shown(dayFormatter), in: text, locale: dayFormatter.locale, timeZone: .current) : text
        #endif
    }

    #if !canImport(Darwin)
    private static let dayFormatter: DateFormatter = {
        let f = clockFormatter(includeDate: true)
        f.timeStyle = .none
        return f
    }()

    static func namingNearDay(_ date: Date, writtenAs day: @autoclosure () -> String, in text: String, now: Date = Date(), locale: Locale, timeZone: TimeZone) -> String {
        let calendar = gregorian(timeZone), utc = gregorian(LoomDate.utc)
        let fields: Set<Calendar.Component> = [.year, .month, .day]
        guard let today = utc.date(from: calendar.dateComponents(fields, from: now)), let near = utc.date(from: calendar.dateComponents(fields, from: date)),
              let distance = utc.dateComponents([.day], from: today, to: near).day, (-2...2).contains(distance) else { return text }
        let name = Date.AnchoredRelativeFormatStyle(anchor: near, allowedFields: [.day], presentation: .named, unitsStyle: .wide, locale: locale, calendar: utc, capitalizationContext: .beginningOfSentence).format(today)
        let countsDays = name.unicodeScalars.contains { $0.properties.generalCategory == .decimalNumber }
        guard !countsDays, let range = text.range(of: day()) else { return text }
        return text.replacingCharacters(in: range, with: name)
    }
    #endif

    #if canImport(Darwin)
    @available(macOS 10.15, *)
    private static func relative(_ date: Date, to reference: Date, locale: Locale, timeZone: TimeZone) -> String {
        relativeFormatter(locale, timeZone).localizedString(for: date, relativeTo: reference)
    }

    @available(macOS 10.15, *)
    private static func relative(_ count: Int, unit: Int, locale: Locale, timeZone: TimeZone) -> String {
        var fields = DateComponents()
        fields.setValue(count, for: ([.year, .month, .weekOfMonth, .day, .hour, .minute, .second] as [Calendar.Component])[unit])
        return relativeFormatter(locale, timeZone).localizedString(from: fields)
    }

    @available(macOS 10.15, *)
    private static func relativeFormatter(_ locale: Locale, _ timeZone: TimeZone) -> RelativeDateTimeFormatter {
        kept(.relative(locale, timeZone)) {
            let f = RelativeDateTimeFormatter()
            f.locale = locale
            f.calendar = gregorian(timeZone)
            return f
        }
    }

    @available(macOS 10.15, *)
    static func size(_ count: Double, exponent: Int, locale: Locale) -> String? {
        let units: [UnitInformationStorage] = [.bytes, .kilobytes, .megabytes, .gigabytes, .terabytes, .petabytes]
        let formatter = kept(.size(locale)) {
            let f = MeasurementFormatter()
            f.locale = locale
            f.unitOptions = .providedUnit
            f.numberFormatter.maximumFractionDigits = 1
            return f
        }
        formatter.unitStyle = exponent == 0 ? .long : .medium
        return formatter.string(from: Measurement(value: count, unit: units[exponent]))
    }

    static func duration(_ seconds: Double, isFull: Bool, locale: Locale) -> String? {
        let hasHours = !isFull || seconds >= 3_600
        let formatter = kept(.duration(locale, isFull, hasHours)) {
            let f = DateComponentsFormatter()
            var calendar = isFull ? Calendar.current : Calendar(identifier: .gregorian)
            calendar.locale = locale
            f.calendar = calendar
            f.allowedUnits = isFull ? (hasHours ? [.hour, .minute, .second] : [.minute, .second]) : [.day, .hour, .minute, .second]
            f.unitsStyle = isFull ? .full : .abbreviated
            if !isFull { f.maximumUnitCount = 2 }
            return f
        }
        return formatter.string(from: seconds)
    }
    #else
    private static func relative(_ date: Date, to reference: Date, locale: Locale, timeZone: TimeZone) -> String {
        let elapsed = gregorian(timeZone).dateComponents([.year, .month, .weekOfMonth, .day, .hour, .minute, .second], from: reference, to: date)
        let largest = relativeUnits.firstIndex { (elapsed.value(for: $0.component) ?? 0) != 0 } ?? 6
        return relative(elapsed.value(for: relativeUnits[largest].component) ?? 0, unit: largest, locale: locale, timeZone: timeZone)
    }

    private static let relativeUnits: [(component: Calendar.Component, field: Date.RelativeFormatStyle.Field)] = [
        (.year, .year), (.month, .month), (.weekOfMonth, .week), (.day, .day), (.hour, .hour), (.minute, .minute), (.second, .second),
    ]

    private static func relative(_ count: Int, unit: Int, locale: Locale, timeZone: TimeZone) -> String {
        let largest = relativeUnits[unit]
        let start = Date(timeIntervalSinceReferenceDate: 0), calendar = gregorian(LoomDate.utc)
        let end = calendar.date(byAdding: largest.component, value: abs(count), to: start) ?? start
        return Date.AnchoredRelativeFormatStyle(anchor: count < 0 ? start : end, allowedFields: [largest.field], presentation: .numeric, unitsStyle: .wide, locale: locale, calendar: calendar).format(count < 0 ? end : start)
    }

    static func size(_ count: Double, exponent: Int, locale: Locale) -> String? {
        let units: [ByteCountFormatStyle.Units] = [.bytes, .kb, .mb, .gb, .tb, .pb]
        let sampleCount = Int64(min(count.rounded(), 999))
        let style = ByteCountFormatStyle(style: .decimal, allowedUnits: units[exponent], spellsOutZero: false, includesActualByteCount: false, locale: locale)
        let sample = style.format((0..<exponent).reduce(sampleCount) { bytes, _ in bytes * 1_000 })
        guard let sampleNumber = number(NSNumber(value: sampleCount), .decimal, digits: 1, locale: locale), let shown = number(NSNumber(value: count), .decimal, digits: 1, locale: locale),
              let range = sample.range(of: sampleNumber) else { return nil }
        return sample.replacingCharacters(in: range, with: shown)
    }

    static func duration(_ seconds: Double, isFull: Bool, locale: Locale) -> String? {
        let total = Int64(seconds)
        if isFull { return Duration.seconds(total).formatted(.units(allowed: [.hours, .minutes, .seconds], width: .wide).locale(locale)) }
        var rest = total
        let shown = [86_400, 3_600, 60, 1].filter { (length: Int64) in
            defer { rest %= length }
            return rest >= length
        }
        let smallest = shown.prefix(2).last ?? 1
        let rounded = (total + smallest / 2) / smallest * smallest
        return Duration.seconds(rounded).formatted(.units(allowed: [.days, .hours, .minutes, .seconds], width: .narrow).locale(locale))
    }
    #endif

    static func formatISO8601(_ date: Date, in zone: TimeZone, fractionalSeconds: Bool) -> String {
        lock.lock()
        defer { lock.unlock() }
        let zone = formatterZone(zone, at: date)
        let formatter = kept(.iso(zone, fractionalSeconds)) {
            let f = ISO8601DateFormatter()
            f.timeZone = zone
            f.formatOptions = fractionalSeconds ? [.withInternetDateTime, .withFractionalSeconds] : [.withInternetDateTime]
            return f
        }
        return formatter.string(from: date)
    }
}

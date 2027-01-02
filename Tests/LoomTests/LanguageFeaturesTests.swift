import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LanguageFeaturesTests: XCTestCase {
    private func compile(_ source: String) throws -> Document {
        let document = try LoomCompiler.compile(source)
        let bytes = document.encoded()
        let decoded = try Document(data: bytes)
        XCTAssertEqual(decoded.encoded(), bytes)
        return decoded
    }

    private func text(_ runtime: LoomRustSession) -> [String] { texts(runtime.root) }

    private final class ManualTimers {
        final class Entry {
            let kind: LoomTimerKind
            let delay: Double
            let fire: () -> Void
            var cancelled = false
            init(kind: LoomTimerKind, delay: Double, fire: @escaping () -> Void) {
                self.kind = kind
                self.delay = delay
                self.fire = fire
            }
        }
        var entries: [Entry] = []
        func schedule(_ kind: LoomTimerKind, _ delay: Double, _ fire: @escaping () -> Void) -> () -> Void {
            let entry = Entry(kind: kind, delay: delay, fire: fire)
            entries.append(entry)
            return { entry.cancelled = true }
        }
        func fireAll(maxDelay: Double = .infinity) {
            let due = entries.filter { !$0.cancelled && $0.delay <= maxDelay }.sorted { $0.delay < $1.delay }
            for entry in due where !entry.cancelled { entry.fire() }
        }
    }

    func testLocalizedFormattingUsesTheRuntimeEnvironment() throws {
        final class Environment: LoomEnvironment {
            let loomLocale = Locale(identifier: "de_DE")
            let loomTimeZone = TimeZone(secondsFromGMT: 0)!
            var calls: [[Value]] = []
            func localized(_ key: String) -> String { key }
            func formatted(_ key: String, _ args: [Value]) -> String? {
                guard key == "Inbox.Messages_other" else { return nil }
                calls.append(args)
                return "Nachrichten"
            }
        }
        let environment = Environment()
        let document = try compile("""
        VStack {
            Text(formatNumber(1234.5, 1))
            Text(formatDate(0, "long"))
            Text(l10nPlural("Inbox.Messages", 4, "inbox"))
        }
        """)
        XCTAssertEqual(text(LoomRustSession(document: document, environment: environment)), ["1.234,5", "1. Januar 1970", "Nachrichten"])
        XCTAssertEqual(environment.calls, [[4, "inbox"]])
    }

    func testTimersCaptureLocalsAndCancelWhenRuntimeIsReplaced() throws {
        let timers = ManualTimers()
        LoomActionTimers.scheduleFactory = timers.schedule
        defer { LoomActionTimers.scheduleFactory = nil }
        let document = try compile("""
        state count = 0
        on schedule(amount) {
            var local = amount
            throttle("key", 1) { count += 100 }
            after(0.02) { count += local }
            local = 999
        }
        Text(count)
        """)
        let runtime = LoomRustSession(document: document, trust: .user)
        XCTAssertTrue(runtime.handle("schedule", [4]))
        XCTAssertTrue(runtime.handle("schedule", [5]))
        timers.fireAll(maxDelay: 0.5)
        XCTAssertEqual(runtime.value(of: "count"), 109)
        XCTAssertTrue(runtime.handle("schedule", [6]))
        let replacement = LoomRustSession(document: document)
        runtime.replacement = replacement
        timers.fireAll()
        XCTAssertEqual(runtime.value(of: "count"), 109)
        XCTAssertEqual(replacement.value(of: "count"), 0)
    }

    func testUserTimerLimitsAndRuntimeLifetime() throws {
        let timers = ManualTimers()
        LoomActionTimers.scheduleFactory = timers.schedule
        defer { LoomActionTimers.scheduleFactory = nil }
        let schedules = Array(repeating: "after(0.03) { count += 1 }", count: 33).joined(separator: "\n")
        let document = try compile("state count = 0\non start { \(schedules) }\nText(count)")
        var runtime: LoomRustSession? = LoomRustSession(document: document, trust: .user)
        XCTAssertTrue(runtime?.handle("start") == true)
        timers.fireAll()
        XCTAssertEqual(runtime?.value(of: "count"), 32)
        XCTAssertTrue(runtime?.handle("start") == true)
        weak let weakRuntime = runtime
        runtime = nil
        XCTAssertNil(weakRuntime)
    }
}

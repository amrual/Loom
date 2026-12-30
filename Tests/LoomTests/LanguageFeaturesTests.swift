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

    private func launch(_ source: String) throws -> LoomRustSession { LoomRustSession(document: try compile(source)) }
    private func text(_ runtime: LoomRustSession) -> [String] { texts(runtime.root) }

    func testCaseSortOfAnyAlphabetFollowsTheConvertedStrings() throws {
        let runtime = try launch("""
        state result = []
        on sortRows(rows, key) { result = sort(rows, key) }
        Text("")
        """)
        let parts = ["анна", "Анна", "АННА", "ё", "Ё", "е\u{308}", "й", "и\u{306}", "Straße", "STRASSE", "İ", "ı", "Σ", "ς", "ﬁ", "é", "E\u{301}", "中", "👍", " ", "b", "B", "\u{0}"]
        var lists: [[Value]] = (0..<300).map { size in
            (0..<size % 40).map { _ in
                switch Int.random(in: 0..<12) {
                case 0 where size % 3 == 0: return .null
                case 1 where size % 3 == 0: return .int(size)
                case 2 where size % 3 == 0: return ["upper": "Б", "lower": "а"]
                default: return .string((0..<Int.random(in: 0...4)).map { _ in parts.randomElement() ?? "" }.joined())
                }
            }
        }
        let long = String(repeating: "Ж", count: 300_000)
        lists.append([.string(long + "б"), .string(long + "А"), "я", .string(long + "а"), "А"])
        for list in lists {
            for name in ["upper", "lower"] {
                func key(_ value: Value) -> String? {
                    if case let .record(record) = value { return record[name]?.asString }
                    guard let text = value.asString else { return nil }
                    return name == "upper" ? text.uppercased() : text.lowercased()
                }
                let expected = list.sorted {
                    guard let a = key($0) else { return false }
                    guard let b = key($1) else { return true }
                    return a < b
                }
                XCTAssertTrue(runtime.handle("sortRows", [.list(list), .string(name)]))
                let result = try XCTUnwrap(runtime.value(of: "result")?.asList)
                XCTAssertEqual(result, expected, name)
                XCTAssertEqual(result.map { Array($0.text.utf8) }, expected.map { Array($0.text.utf8) }, name)
            }
        }
    }

    func testCaseSortKeepsOriginalStringsAndStableTies() throws {
        let runtime = try launch("""
        state result = []
        on sortRows(rows, key) { result = sort(rows, key) }
        Text("")
        """)
        let ascii = ["beta", "BETA", "a", "A", "A!", "a!", "a_b", "[", "Z", "z", "", "a\r\n", "a\n", "@"]
        let prefix = String(repeating: "Ab", count: 16)
        let long = [prefix + "x", prefix, prefix + "X", prefix + "[", prefix + "a"]
        let mixed = ascii + ["ß", "SS", "İ", "i", "Σ", "café", "cafe\u{301}"]
        for names in [ascii, long, mixed] {
            for field in ["lower", "upper"] {
                let key: (String) -> String = { field == "upper" ? $0.uppercased() : $0.lowercased() }
                let expected = names.sorted { key($0) < key($1) }
                XCTAssertTrue(runtime.handle("sortRows", [.list(names.map(Value.string)), .string(field)]))
                let result = try XCTUnwrap(runtime.value(of: "result")?.asList)
                XCTAssertEqual(result.map { Array($0.text.utf8) }, expected.map { Array($0.utf8) })
            }
        }
    }

    func testLanguageProgramsRoundTripThroughTheSwiftEncoder() throws {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
        let file = root.appendingPathComponent("rust/tools/tests/fixtures/language_features.txt")
        let programs = try String(contentsOf: file, encoding: .utf8)
            .replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "@@ ").dropFirst()
        XCTAssertEqual(programs.count, 44)
        for program in programs {
            let parts = program.split(separator: "\n", maxSplits: 1)
            let source = String(try XCTUnwrap(parts.last)).trimmingCharacters(in: .newlines)
            _ = try compile(source)
        }
    }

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

    func testAfterDebounceAndCancelledInterval() throws {
        let timers = ManualTimers()
        LoomActionTimers.scheduleFactory = timers.schedule
        defer { LoomActionTimers.scheduleFactory = nil }
        let runtime = try launch("""
        state count = 0
        on start {
            let clock = every(0.02) { count += 100 }
            clock.cancel()
            after(0.02) { count += 1 }
            debounce("search", 0.03) { count += 1000 }
            debounce("search", 0.03) { count += 10 }
        }
        Text(count)
        """)
        XCTAssertTrue(runtime.handle("start"))
        timers.fireAll()
        XCTAssertEqual(runtime.value(of: "count"), .int(11))
    }

    func testModuleFuncsMadeOfOnePureCallAreLinked() throws {
        let modules = [
            "./base.loom": "func shout(value) { upper(value) }",
            "./size.loom": """
            import format
            func size(value) { format.bytes(value) }
            """,
            "./parts.loom": """
            import "./base.loom"
            func heading(value) { shout(value) }
            component Tile { Text(heading("component")) }
            """,
        ]
        let document = try LoomCompiler.compile("""
        import parts from "./parts.loom"
        import "./size.loom"
        func total(value) { size(value) }
        VStack { parts.Tile(); Text(parts.heading("direct")); Text(total(1536)) }
        """, modules: { path, _ in
            LoomModuleSource(id: path, text: try XCTUnwrap(modules[path]))
        })
        XCTAssertEqual(text(LoomRustSession(document: document, libraries: .standard)), ["COMPONENT", "DIRECT", "1.5 KB"])
        XCTAssertThrowsError(try LoomCompiler.compile("""
        import actions from "./actions.loom"
        Text(actions.save("entry"))
        """, modules: { path, _ in
            LoomModuleSource(id: path, text: "func save(value) { store(value) }")
        })) { error in
            XCTAssertTrue(String(describing: error).contains("actions.save is not a function actions exports"), "\(error)")
        }
    }

    func testLetsBeforeOneActionCallMakeAnActionFunction() throws {
        let document = try compile(#"""
        import format
        import scroll
        enum Edit { none, append(string) }
        state items = ["a", "b"]
        state open = false
        state job = "4"
        state sizes = []
        func add(title) {
            let item = trim(title)
            items.append(item)
        }
        func addTwice(title) {
            let doubled = title + title
            add(doubled)
        }
        func addOnce(title) { addTwice(title) }
        func drop(title) {
            let index = indexOf(items, title)
            items.remove(at: index)
        }
        func flip(count) {
            let times = count
            open.toggle()
        }
        func stop(id) {
            let row = "row-\(id)"
            job.cancel()
        }
        func jump(id) {
            let row = "row-\(id)"
            scroll.to(row)
        }
        func report(kilobytes) {
            let bytes = kilobytes * 1024
            emit("measured", bytes)
        }
        on measured(bytes) { sizes = [shown(bytes)] }
        func shown(bytes) {
            let whole = round(bytes)
            format.bytes(whole)
        }
        func caption(bytes) {
            let size = shown(bytes)
            bracketed(size)
        }
        func bracketed(text) = "[" + text + "]"
        func edit(title) {
            let item = trim(title)
            Edit.append(item)
        }
        on go() { add(" c "); addOnce("d"); drop("a"); flip(1); stop(1); jump(1); report(2) }
        VStack { Text(caption(1536)); Text(match(edit(" x "), Edit.append, title => title, "none")) }
        """#)
        let runtime = LoomRustSession(document: document, libraries: .standard)
        XCTAssertEqual(text(runtime), ["[1.5 KB]", "x"])
        XCTAssertTrue(runtime.handle("go"))
        XCTAssertEqual(runtime.value(of: "items"), .list(["b", "c", "dd"]))
        XCTAssertEqual(runtime.value(of: "open"), .bool(true))
        XCTAssertEqual(runtime.value(of: "sizes"), .list(["2 KB"]))
    }

    func testTypeAndModuleCompletion() {
        func labels(_ text: String, data: LoomCompletionData = .init()) -> [String] {
            let source = text as NSString
            let cursor = source.range(of: "|").location
            return LoomCompletion.complete(source.replacingCharacters(in: NSRange(location: cursor, length: 1), with: ""), cursor: cursor, data: data).items.map(\.label)
        }
        XCTAssertEqual(labels("""
        type Message { text: string, date: int? }
        state messages: [Message] = [["text": "Hello"]]
        VStack { for message in messages { Text(message.te|) } }
        """), ["text", "date"])
        XCTAssertEqual(labels("""
        type Message { text: string }
        type Envelope { message: Message }
        state envelope: Envelope = ["message": ["text": "Hello"]]
        Text(envelope["message"].te|)
        """), ["text"])
        XCTAssertEqual(labels("enum Tab { all, unread }\nText(Tab.|)"), ["all", "unread"])
        var data = LoomCompletionData()
        data.moduleResolver = { path, _ in LoomModuleSource(id: path, text: "component Tile { Text(1) }; let title = \"Inbox\"") }
        XCTAssertEqual(labels("import parts from \"./parts.loom\"\nparts.|", data: data), ["Tile", "title"])
        let browser = LoomCompletion.browserSections(source: "import parts from \"./parts.loom\"", data: data)
        let module = browser.first { $0.title == "Imported Modules" }
        XCTAssertEqual(module?.items.map(\.qualifiedName), ["parts.Tile", "parts.title"])
        XCTAssertEqual(module?.items.last?.insertTemplate, "parts.title")
    }

    func testCompletionOffersEnumCasesAfterAnAssignment() {
        let source = "enum Mode { idle, busy }\nstate mode: Mode = .idle\nButton(\"Go\") { mode = . }"
        let cursor = (source as NSString).range(of: ". }").location + 1
        let items = LoomCompletion.complete(source, cursor: cursor, data: LoomCompletionData()).items
        XCTAssertEqual(items.map(\.label), ["idle", "busy"])
    }

    func testCompletionOffersRecordFieldsAfterOptionalChaining() {
        let source = "type Item { title: string }\nstate item: Item = [\"title\": \"a\"]\nText(item?.)"
        let cursor = (source as NSString).range(of: "?.").location + 2
        let items = LoomCompletion.complete(source, cursor: cursor, data: LoomCompletionData()).items
        XCTAssertEqual(items.map(\.label), ["title"])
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

    func testVersion7GoldenWithTimersAndBuiltin() throws {
        let source = """
        state input = "abc"
        state output = ""
        on run { after(0.5) { output = sha256(input) } }
        Text(output)
        """
        let document = try compile(source)
        let hex = document.encoded().map { String(format: "%02x", $0) }.joined()
        XCTAssertEqual(hex, "4c4f4f4d0700050005696e70757403616263066f75747075740372756e0000020105020305000003010101010004000000000000e03f02010009330101010c00010000010001020103000100010000000104000000070000")
        var malformed = document.encoded()
        malformed[4] = 6
        XCTAssertThrowsError(try Document(data: malformed))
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

    func testRejectedDebouncePreservesPendingWorkAndReturnsNil() throws {
        let timers = ManualTimers()
        LoomActionTimers.scheduleFactory = timers.schedule
        defer { LoomActionTimers.scheduleFactory = nil }
        let document = try compile("""
        state result = ""
        state rejected = "previous handle"
        on schedule {
            debounce("search", 0.02) { result = "valid" }
            rejected = debounce("search", 301) { result = "invalid" }
        }
        Text(result)
        """)
        let runtime = LoomRustSession(document: document, trust: .user)
        runtime.handle("schedule")
        XCTAssertEqual(runtime.lastActionError, "timer limit")
        XCTAssertEqual(runtime.value(of: "rejected"), "previous handle")
        timers.fireAll()
        XCTAssertEqual(runtime.value(of: "result"), "valid")
    }

    func testDocCatalogPreservesPipesInsideCodeSpansInMarkdownTables() throws {
        let views = Dictionary(uniqueKeysWithValues: LoomDocCatalog.viewEntries.map { ($0.name, $0.detail) })

        let toggle = try XCTUnwrap(views["Toggle"])
        XCTAssertTrue(toggle.hasPrefix("A switch, 44x24."), toggle)
        XCTAssertTrue(toggle.contains("Tests `tap` it."), toggle)

        let codeField = try XCTUnwrap(views["CodeField"])
        XCTAssertTrue(codeField.contains("\"type\" | \"delete\" | \"paste\""), codeField)
        XCTAssertTrue(codeField.contains("shakes it for a wrong code."), codeField)

        let lazyGrid = try XCTUnwrap(views["LazyGrid"])
        XCTAssertTrue(lazyGrid.contains("`.section()` or `.sticky()`"), lazyGrid)
        XCTAssertTrue(lazyGrid.contains("Use it instead of a `List` of chunked `HStack` rows;"), lazyGrid)

        let searchField = try XCTUnwrap(views["SearchField"])
        XCTAssertTrue(searchField.contains("`onFocus { … }`"), searchField)
        XCTAssertTrue(searchField.contains("tests read the slot."), searchField)

        let chart = try XCTUnwrap(views["Chart"])
        XCTAssertTrue(chart.hasPrefix("An interactive chart drawn by Loom"), chart)
        XCTAssertTrue(chart.contains("`onZoom` and `onZoomOut`."), chart)
    }
}

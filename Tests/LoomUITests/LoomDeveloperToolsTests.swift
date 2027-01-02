import AppKit
@testable import LoomCore
import LoomCompiler
@testable import LoomTools
import LoomUI
import XCTest

final class LoomDeveloperToolsTests: XCTestCase {
    private func workspace() throws -> URL {
        let url = try temporaryFolder()
        return url
    }

    private func write(_ name: String, _ source: String, to folder: URL) throws -> URL {
        let url = folder.appendingPathComponent(name)
        try source.write(to: url, atomically: true, encoding: .utf8)
        return url
    }

    func testStringSearchRanksEveryWordBeforeApplyingTheLimit() throws {
        let folder = try workspace()
        var strings = ["Chat.Pin": "A", "Chat.PinRow": "B", "Pin.Chat": "C", "Chat": "Pin", "Room": "Chat Pin", "Chat.Title": "Other"]
        let host = LoomDirectoryHost(bundled: { [:] }, overrides: folder, renderDirectory: folder, prelude: nil,
                                     context: { LoomUIContext(theme: .light, localize: { $0 }) }, strings: { strings })
        func keys(_ query: String, _ limit: Int) -> [String] {
            host.strings(matching: query, limit: limit).map(\.key)
        }
        XCTAssertEqual(keys("CHAT.Pin", 9), ["Chat.Pin", "Chat.PinRow", "Pin.Chat", "Chat", "Room"])
        XCTAssertEqual(keys("chat pin", 2), ["Chat.Pin", "Pin.Chat"])
        XCTAssertTrue(keys(" . ", 9).isEmpty)
        XCTAssertTrue(keys("chat", 0).isEmpty)
        XCTAssertTrue(keys("chat", -1).isEmpty)
        strings = ["Café": "Écran", "Écran": "Cafe\u{301}"]
        XCTAssertEqual(keys("cafe\u{301}", 2), ["Café", "Écran"])
    }

    func testFlowDrivesTheRenderedScreenAndRejectsFalseExpectations() throws {
        let folder = try workspace()
        _ = try write("send.loom", """
        state message = ""
        VStack {
            TextField(text: $message).id("input")
            Button("Send") { emit("send", message) }.disabled(message == "").id("send")
        }
        """, to: folder)
        let fixture = try write("send.test.loom", """
        test "disabled send" {
            set(message: ""); expect(element("send").disabled)
            tap("send"); expectEvent("send", count: 0)
            type("input", "hello"); expect(state("message") == "hello")
            expect(element("send").visible && element("send").frame.width > 0)
            tap("send"); expectEvent("send", args: ["hello"], count: 1)
            focus("send"); key("return"); expectEvent("send", count: 2)
            set(message: ""); expect(element("send").disabled)
            key("return"); key("enter"); key("space"); expectEvent("send", count: 2)
            set(message: "again"); key("space"); expectEvent("send", count: 3)
        }
        test "failure" { expect(element("missing").exists) }
        """, to: folder)
        let report = try LoomDeveloperTools().test(fixture)
        XCTAssertEqual(report.passed, 1)
        XCTAssertEqual(report.failed, 1)
        XCTAssertEqual(try LoomDeveloperTools().test(fixture, filter: "disabled").failed, 0)
    }

    func testFailedExpectationsShowTheirValuesAndTimersRunUnderAdvance() throws {
        let folder = try workspace()
        _ = try write("timed.loom", """
        state toast = false
        state query = ""
        state result = ""
        state ticks = 0
        VStack {
            Button("Show") { toast = true; after(1.5) { toast = false } }.id("show")
            TextField("Query", text: $query).onChange { debounce("query", 0.5) { result = query } }.accessibilityLabel("Query").id("query")
            Button("Tick") { every(0.1) { ticks += 1 } }.id("tick")
            if toast { Text("Copied").id("toast") }
            Text("one").id("twice")
            Text("two").frame(width: 0, height: 0).id("twice")
            Spacer()
        }
        """, to: folder)
        let fixture = try write("timed.test.loom", """
        test "after" { tap("show"); advance(1400); expect(element("toast").exists); advance(200); expect(!element("toast").exists) }
        test "debounce" { type("query", "a"); advance(300); type("query", "b"); advance(300); expect(result == ""); advance(300); expect(result == "ab") }
        test "every" { tap("tick"); advance(1000); expect(ticks == 10) }
        test "sized match" { expect(element("twice").text == "one" && element("twice").frame.width > 0) }
        test "compare" { expect(element("twice").text == "two") }
        test "conjunct" { expect(ticks == 0 && !element("twice").exists) }
        test "missing" { expect(element("zzz").frame.width == 1) }
        """, to: folder)
        let report = try LoomDeveloperTools().test(fixture)
        let errors = Dictionary(uniqueKeysWithValues: report.tests.map { ($0.name, $0.error ?? "") })
        XCTAssertEqual(errors["after"], "")
        XCTAssertEqual(errors["debounce"], "")
        XCTAssertEqual(errors["every"], "")
        XCTAssertEqual(errors["sized match"], "")
        XCTAssertEqual(errors["compare"], "expectation failed: element(\"twice\").text == \"two\": element(\"twice\").text is \"one\", expected \"two\"")
        XCTAssertEqual(errors["conjunct"], "expectation failed: !element(\"twice\").exists: element(\"twice\").exists is true")
        XCTAssertEqual(errors["missing"]?.hasPrefix("no element has id zzz, so element(\"zzz\").frame has no value"), true)
    }

    func testVirtualDeliveriesKeepDeadlineAndInsertionOrderWhenTimersRepeatOrCancel() throws {
        let session = LoomMockSession()
        var delivered: [String] = []
        _ = session.scheduleTimer(.after, seconds: 0.020) {
            delivered.append("first")
            _ = session.scheduleTimer(.after, seconds: 0) { delivered.append("nested") }
        }
        let cancelRepeating = try XCTUnwrap(session.scheduleTimer(.every, seconds: 0.010) {
            delivered.append("repeat")
        })
        _ = session.scheduleTimer(.after, seconds: 0.020) { delivered.append("second") }
        let cancelPending = try XCTUnwrap(session.scheduleTimer(.after, seconds: 0.015) {
            delivered.append("cancelled")
        })
        _ = session.scheduleTimer(.after, seconds: 0.005) { delivered.append("early") }
        cancelPending()

        try session.advance(19, settle: {})
        XCTAssertEqual(delivered, ["early", "repeat"])
        try session.advance(1, settle: {})
        XCTAssertEqual(delivered, ["early", "repeat", "first", "second", "repeat", "nested"])
        cancelRepeating()
        try session.advance(100, settle: {})
        XCTAssertEqual(delivered, ["early", "repeat", "first", "second", "repeat", "nested"])
    }

    func testPinnedStickyHeadersAreWhereTheyAreDrawn() throws {
        let folder = try workspace()
        _ = try write("pinned.loom", """
        state rows = map(range(60), i => ["id": i + 1, "header": i % 10 == 0])
        ScrollView {
            List(spacing: 0) {
                for r in rows key r.id {
                    if r.header { Text("Header \\(r.id)").padding(8).fillWidth().background(.accent).sticky().id("h-\\(r.id)") }
                    else { Text("Row \\(r.id)").padding(12).fillWidth().background(.card).id("r-\\(r.id)") }
                }
            }
        }.id("list")
        """, to: folder)
        let fixture = try write("pinned.test.loom", """
        test "pinned" { scroll(600, id: "list"); expect(element("h-11").visible && element("h-11").frame.y == 0) }
        """, to: folder)
        let report = try LoomDeveloperTools().test(fixture)
        XCTAssertEqual(report.failed, 0, report.tests.compactMap(\.error).joined(separator: "\n"))
    }

    func testHorizontalScrollWorksInFixtures() throws {
        let folder = try workspace()
        _ = try write("strip.loom", """
        ScrollView(.horizontal) {
            Rect().frame(width: 1500, height: 60)
        }.id("strip")
        """, to: folder)
        let fixture = try write("strip.test.loom", """
        test "scroll the strip" {
            scroll(60); expect(element("strip").scrollOffset == 60)
        }
        """, to: folder)
        let tools = LoomDeveloperTools()
        XCTAssertEqual(try tools.test(fixture).passed, 1)
    }

    func testDiagnosticsRecordOnlyChangedRecordPatchesWithTheirPreviousValue() throws {
        let folder = try workspace()
        let screen = try write("record.loom", """
        state data = ["count": 1]
        Text(data.count)
        """, to: folder)
        let tools = LoomDeveloperTools()
        let diagnostics = LoomDiagnostics()
        var entries: [LoomDiagnostics.Entry] = []
        diagnostics.onEntry = { entries.append($0) }
        let session = try tools.makeSession(tools.compile(screen), scenario: LoomScenario(), diagnostics: diagnostics)
        let runtime = session.view.runtime
        let slot = try XCTUnwrap(runtime.document.slot(named: "data"))
        XCTAssertFalse(runtime.set(slot: slot, .record(["count": .int(1)])))
        XCTAssertTrue(runtime.set(slot: slot, .record(["count": .int(2)])))
        XCTAssertEqual(entries.map(\.kind), ["state"])
        XCTAssertEqual(entries.first?.previous, .record(["count": .int(1)]))
        XCTAssertEqual(entries.first?.value, .record(["count": .int(2)]))
    }

    func testRecordingReleasesTheSessionRuntimeAndDiagnostics() throws {
        let folder = try workspace()
        let file = try write("release.loom", """
        import text
        Text(text.digits("a1")).id("value")
        """, to: folder)
        weak var view: LoomMacPageView?
        weak var runtime: LoomRustSession?
        weak var diagnostics: LoomDiagnostics?
        try autoreleasepool {
            let tools = LoomDeveloperTools()
            let recorder = LoomDiagnostics()
            var recorded = false
            recorder.onEntry = { _ in recorded = true }
            let session = try tools.makeSession(tools.compile(file), scenario: LoomScenario(), diagnostics: recorder)
            view = try XCTUnwrap(session.view as? LoomMacPageView)
            runtime = session.view.runtime
            diagnostics = recorder
            XCTAssertTrue(recorded)
        }
        XCTAssertNil(view)
        XCTAssertNil(runtime)
        XCTAssertNil(diagnostics)
    }

    func testLibraryDocsNameTheNextPart() throws {
        XCTAssertTrue(try XCTUnwrap(LoomDocs.lookup("libraries 1")).contains("loom docs libraries 2"))
        XCTAssertTrue(try XCTUnwrap(LoomDocs.lookup("libraries 2")).hasPrefix("libraries: part 2 of"))
    }

    func testNumberedReferenceKeepsTheRequestingHostsComponents() throws {
        let folder = try workspace()
        let source = (0..<200).map { "component Card\($0) { Text(\"Card \($0)\") }" }.joined(separator: "\n")
        let host = LoomDirectoryHost(bundled: { [:] }, overrides: folder, renderDirectory: folder, prelude: source,
                                     context: { LoomUIContext(theme: .light, localize: { $0 }) })
        let tools = LoomAgentTools(host: host)
        let first = try XCTUnwrap(tools.call("loom_docs", ["topic": "reference"])["text"] as? String)
        XCTAssertTrue(first.contains("loom docs reference 2"))
        let second = try XCTUnwrap(tools.call("loom_docs", ["topic": "reference 2"])["text"] as? String)
        XCTAssertTrue(second.hasPrefix("reference: part 2 of"), second)
        XCTAssertTrue(second.contains("Card199"))
    }

    func testExpectCallCountsImplementedStandardActionsSuchAsHaptics() throws {
        let folder = try workspace()
        let tools = LoomDeveloperTools()
        _ = try write("buzz.loom", "import haptic\nstate level = 0\nButton(\"Up\") { level += 1; haptic.tap(\"levelChange\") }.id(\"up\")\nButton(\"Quiet\") { level = 0 }.id(\"quiet\")\n", to: folder)
        _ = try write("buzz.test.loom", """
        test "taps once per step" {
            tap("up")
            expectCall("haptic.tap", args: ["levelChange"], count: 1)
            tap("quiet")
            expectCall("haptic.tap", count: 1)
            tap("up")
            expectCall("haptic.tap", args: ["levelChange"], count: 2)
        }
        """, to: folder)
        let result = try tools.test(folder.appendingPathComponent("buzz.test.loom"))
        XCTAssertEqual(result.passed, 1, result.summary)
        _ = try write("silent.test.loom", "test \"no tap\" { tap(\"quiet\"); expectCall(\"haptic.tap\", count: 1) }\n", to: folder)
        _ = try write("silent.loom", "import haptic\nstate level = 0\nButton(\"Up\") { level += 1; haptic.tap(\"levelChange\") }.id(\"up\")\nButton(\"Quiet\") { level = 0 }.id(\"quiet\")\n", to: folder)
        XCTAssertEqual(try tools.test(folder.appendingPathComponent("silent.test.loom")).failed, 1)
    }

    func testATestUsesTheRequestedTrust() throws {
        let folder = try workspace()
        _ = try write("host.json", """
        {"name": "host", "summary": "Host actions", "functions": [
          {"name": "host.ping", "parameters": [], "optional": 0, "kind": "action", "access": "public", "summary": "Any document"}
        ]}
        """, to: folder)
        _ = try write("open.loom", "import host\nButton(\"Ping\") { host.ping() }.id(\"ping\")\n", to: folder)
        _ = try write("open.test.loom", "test \"pings\" { tap(\"ping\"); expectCall(\"host.ping\") }\n", to: folder)
        let host = try LoomLibraryManifest.load(folder.appendingPathComponent("host.json"))
        for trust in [LoomTrust.untrusted, .user, .app] {
            let tested = try LoomDeveloperTools(libraries: [host], trust: trust).test(folder.appendingPathComponent("open.test.loom"))
            XCTAssertEqual(tested.passed, 1, tested.summary)
        }
    }

    func testScenarioFilesAndThemeExportRoundTrip() throws {
        let folder = try workspace()
        let demoScreen = try write("demo.loom", """
        state title = "Hello"
        state count = 0
        VStack { Text(title).id("t") }
        """, to: folder)
        _ = try write("demo.mock.json", """
        {
          "state": {"title": "Base", "count": 1},
          "libraries": {"text.digits": {"reply": {"handler": "done"}}},
          "scenarios": {
            "darkOnly": {"theme": "dark", "state": {"title": "Night"}},
            "second": {"state": {"count": 2}}
          }
        }
        """, to: folder)
        let scenarios = try LoomScenarioFile.load(beside: demoScreen)
        XCTAssertEqual(scenarios.names, ["default", "darkOnly", "second"])
        let darkScenario = try scenarios.resolve("darkOnly")
        XCTAssertEqual(darkScenario.state["title"], .string("Night"))
        XCTAssertEqual(darkScenario.state["count"], .int(1))
        XCTAssertEqual(darkScenario.theme, "dark")
        let secondScenario = try scenarios.resolve("second")
        XCTAssertEqual(secondScenario.state["title"], .string("Base"))
        XCTAssertEqual(secondScenario.state["count"], .int(2))
        let demoDoc = try LoomDeveloperTools().compile(demoScreen)
        XCTAssertNoThrow(try darkScenario.validate(document: demoDoc, registry: LoomLibraries.standard))

        let graySpace = CGColorSpaceCreateDeviceGray()
        let grayColor = try XCTUnwrap(CGColor(colorSpace: graySpace, components: [0.5, 0.75]))
        let theme = LoomTheme(
            colors: ["accent": LoomTheme.rgb(0x112233, 1), "gray": grayColor],
            fontSizes: ["body": (14, "regular")],
            isDark: true
        )
        let exported = theme.exported
        XCTAssertEqual(exported["isDark"] as? Bool, true)
        let exportedColors = try XCTUnwrap(exported["colors"] as? [String: String])
        XCTAssertEqual(exportedColors["accent"], "#112233ff")
        XCTAssertNotNil(exportedColors["gray"])
        let reimported = try XCTUnwrap(LoomTheme(exported: exported))
        XCTAssertTrue(reimported.isDark)
        XCTAssertEqual(reimported.fontSizes["body"]?.0, 14)
        XCTAssertEqual(reimported.fontSizes["body"]?.1, "regular")
        XCTAssertNotNil(reimported.colors["accent"])
        XCTAssertNotNil(reimported.colors["gray"])
    }
}

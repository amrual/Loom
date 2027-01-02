#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@_spi(LoomDesktop) @testable import LoomTools
import LoomUI
import XCTest

final class DeveloperToolsPortableTests: XCTestCase {
    private var folder: URL!

    override func setUpWithError() throws { folder = try temporaryFolder() }

    private func run(_ screen: String, _ fixture: String, mock: String? = nil, invoke: (name: String, arguments: [Value])? = nil, filter: String? = nil) throws -> [String: String] {
        let file = folder.appendingPathComponent("screen.test.loom")
        try fixture.write(to: file, atomically: true, encoding: .utf8)
        try mock?.write(to: folder.appendingPathComponent("screen.mock.json"), atomically: true, encoding: .utf8)
        let registry = LoomLibraries.standard
        let report = try LoomDeveloperTools().runnerTest(fixture: file, source: screen, registry: registry, invoke: invoke?.arguments.first, filter: filter)
        return Dictionary(uniqueKeysWithValues: report.tests.map { ($0.name, $0.error ?? "") })
    }

    func testMockClockDeliversInOrderAndCancelsRearmedTimers() throws {
        let session = LoomMockSession()
        var log: [String] = []
        let cancel = session.scheduleTimer(.every, seconds: 0.001) { log.append("repeat") }
        _ = session.scheduleTimer(.after, seconds: 0.002) { log.append("once") }
        try session.advance(2, settle: {})
        cancel?()
        try session.advance(5, settle: {})
        XCTAssertEqual(log, ["repeat", "once", "repeat"])
        XCTAssertEqual(session.time, 7)
        XCTAssertThrowsError(try session.advance(.infinity, settle: {}))
    }

    func testAFixtureDrivesTheScreen() throws {
        let screen = """
        state message = ""
        state toast = false
        state invoked = ""
        on invoke(point) { invoked = point }
        VStack {
            TextField(text: $message).id("input")
            Button("Send") { toast = true; emit("send", message); after(1.5) { toast = false } }.disabled(message == "").id("send")
            if toast { Text("Sent").id("toast") }
        }
        """
        let fixture = """
        test "send" {
            expect(invoked == "chat")
            expect(element("send").disabled)
            tap("send"); expectEvent("send", count: 0)
            type("input", "hello"); expect(state("message") == "hello")
            expect(element("send").visible && element("send").frame.width > 0)
            tap("send"); expectEvent("send", args: ["hello"], count: 1)
            advance(1400); expect(element("toast").exists)
            advance(200); expect(!element("toast").exists)
        }
        test "wrong" { expect(element("send").text == "Go") }
        """
        let all = try run(screen, fixture, invoke: ("invoke", [.string("chat")]))
        XCTAssertEqual(all["send"], "")
        XCTAssertEqual(all["wrong"]?.hasPrefix("expectation failed: element(\"send\").text == \"Go\""), true, all["wrong"] ?? "")
        XCTAssertEqual(try run(screen, fixture, invoke: ("invoke", [.string("chat")]), filter: "SEND").keys.sorted(), ["send"])
        XCTAssertThrowsError(try run(screen, fixture, filter: "absent")) { XCTAssertEqual("\($0)", "no tests matched absent") }
    }

    func testStripsAndLazyRowsScroll() throws {
        let errors = try run(#"""
        VStack {
            ScrollView(.horizontal) { Rect().frame(width: 1500, height: 60) }.id("strip")
            ScrollView { List(spacing: 0) { for i in range(200) key i { Text("Row").frame(height: 40).fillWidth().id("row-\(i)") } } }.id("list").grow()
        }
        """#, """
        test "strip" { scroll(60, id: "strip"); expect(element("strip").scrollOffset == 60) }
        test "rows" {
            expect(element("row-0").visible && !element("row-150").exists)
            scroll(6000, id: "list")
            expect(element("row-150").visible && element("row-150").frame.y == element("list").frame.y && !element("row-0").exists)
        }
        """)
        XCTAssertEqual(errors, ["strip": "", "rows": ""])
    }

    func testTheScenarioSetsTheDirection() throws {
        let errors = try run("""
        HStack { Text(env.rtl ? "right" : "left").id("first"); Spacer(); Text("end").id("last") }.frame(width: 300)
        """, """
        test "direction" { expect(element("first").text == "right" && element("first").frame.x > element("last").frame.x) }
        """, mock: #"{"direction":"rtl"}"#)
        XCTAssertEqual(errors, ["direction": ""])
    }

    func testHostTestsCompileScreensAndReadJSON() throws {
        let installed = (LoomCompilation.compile, LoomCompilation.compileWithModules)
        defer { (LoomCompilation.compile, LoomCompilation.compileWithModules) = installed }
        LoomCompilation.useInProcessCompiler()
        XCTAssertNotNil(try LoomCompilation.document("Rect().id(\"a\")", prelude: nil, libraries: nil, trust: .app).symbols)
        XCTAssertThrowsError(try LoomCompilation.document("Rect(", prelude: nil, libraries: nil, trust: .app)) { XCTAssertEqual(($0 as? LoomCompilation.Failure)?.line, 1) }

        let parsed = try JSONSerialization.jsonObject(with: Data(#"{"on":true,"off":false,"one":1,"zero":0,"half":0.5,"name":"a","none":null,"list":[1,true]}"#.utf8))
        let expected: [String: Value] = ["on": .bool(true), "off": .bool(false), "one": .int(1), "zero": .int(0), "half": .double(0.5), "name": .string("a"), "none": .null, "list": .list([.int(1), .bool(true)])]
        XCTAssertEqual(Value(json: parsed), .record(expected))
        XCTAssertEqual(Value(json: ["on": true, "one": 1, "half": 0.5] as [String: Any]), .record(["on": .bool(true), "one": .int(1), "half": .double(0.5)]))
    }

    func testStepsThatUseAScreenRun() throws {
        let screen = #"""
        state picked = 0
        state rows = [1, 2]
        VStack {
            Segments(titles: ["One", "Two"], binding: $picked).id("tabs")
            Text("menu").frame(width: 40, height: 20).onMenu { picked = 1 }.id("other")
            List { for r in rows key r { Text("Row").id("row-\(r)") }.onMove { emit("moved", from, to) } }
        }
        """#
        let errors = try run(screen, """
        test "focus" { focus("tabs") }
        test "key" { key("return") }
        test "menu" { menu("other") }
        test "select" { select("tabs", 1) }
        test "move" { move("row-2", to: 0) }
        """)
        XCTAssertEqual(errors.keys.sorted(), ["focus", "key", "menu", "move", "select"])
        XCTAssertEqual(Set(errors.values), [""], "\(errors)")
    }

    func testAnOpenPageChecksExpressionsAgainstItsOwnState() throws {
        let document = try LoomCompiler.compile("state items = [1, 2]\nText(count(items))")
        let tools = LoomDeveloperTools(), scenario = LoomScenario()
        let session = try LoomDeveloperSession(document, context: tools.context(for: scenario), registry: tools.registry, scenario: scenario, diagnostics: nil, recordCalls: true, trust: tools.trust)
        try session.execute(["expect": "count(items) == 2"])
        try session.execute(["expect": "items"])
        XCTAssertThrowsError(try session.execute(["expect": "count(items) == 3"])) {
            XCTAssertEqual(String(describing: $0), "expectation failed: count(items) == 3: count(items) is 2, expected 3")
        }
        XCTAssertThrowsError(try session.execute(["expect": "missing"])) {
            XCTAssertEqual(String(describing: $0), "unknown state slot missing")
        }
    }

    func testAScenarioMovesARowOfAnOpenPage() throws {
        let file = folder.appendingPathComponent("rows.loom")
        try #"VStack { for r in [1, 2] key r { Text("Row").id("row") }.onMove { emit("moved", from, to) } }"#.write(to: file, atomically: true, encoding: .utf8)
        let tools = LoomDeveloperTools()
        var scenario = LoomScenario()
        scenario.actions = [.record(["move": .list([.string("row"), .int(1)])])]
        let document = try LoomCompiler.compile(String(contentsOf: file, encoding: .utf8), prelude: tools.profile.prelude ?? "", libraries: tools.registry, trust: tools.trust, sourceID: file.resolvingSymlinksInPath().path, performanceChecks: false)
        let session = try LoomDeveloperSession(document, context: tools.context(for: scenario), registry: tools.registry, scenario: scenario, diagnostics: nil, recordCalls: true, trust: tools.trust)
        try session.playScenario()
        XCTAssertEqual(session.test.events.map { $0.arguments }, [[.int(0), .int(1)]])
    }

    func testThemeFoldersAreWrittenAndReadBack() throws {
        let day = LoomThemeArtifact.exported(colors: ["veil": "#00000080"], fontSizes: ["body": (13.5, "medium")], isDark: false)
        var drawn: [String] = []
        for _ in 1...2 { LoomThemeArtifact.export([("day", day)], to: folder, imageNames: ["icon"], png: { drawn.append($0); return Data([1]) }) }
        XCTAssertEqual(drawn, ["icon"])
        let read = try XCTUnwrap(LoomThemeArtifact.themes(in: folder).first)
        XCTAssertEqual([read.name, read.theme.fontSizes["body"]?.1, "\(read.theme.fontSizes["body"]?.0 ?? 0)"], ["day", "medium", "13.5"])
        XCTAssertEqual(read.theme.colors["veil"], LoomTheme.rgb(0, 128.0 / 255))
        XCTAssertNil(LoomTheme(exported: ["isDark": true]))
    }
}
#endif

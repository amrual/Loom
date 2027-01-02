import AppKit
@testable import LoomCore
import LoomCompiler
@_spi(LoomDesktop) @testable import LoomTools
import LoomUI
import XCTest

final class LoomDeveloperToolsTests: XCTestCase {
    private func write(_ name: String, _ source: String, to folder: URL) throws -> URL {
        let url = folder.appendingPathComponent(name)
        try source.write(to: url, atomically: true, encoding: .utf8)
        return url
    }

    func testAScenarioSwipesAndMovesARowOfALazyList() throws {
        let file = try write("lazy.loom", """
        state log = "none"
        ScrollView {
            List {
                for n in range(0, 200) key n {
                    Text("Item \\(n)").padding(12).id("item-\\(n)")
                        .reveal(trailing: [["id": "delete", "title": "Delete"]]) { log = "\\(action) \\(n)" }
                }.onMove { log = "moved \\(from) \\(to)" }
            }
        }.frame(height: 200)
        """, to: temporaryFolder())
        let tools = LoomDeveloperTools()
        let document = try LoomCompiler.compile(String(contentsOf: file, encoding: .utf8), prelude: tools.profile.prelude ?? "", libraries: tools.registry, trust: tools.trust, sourceID: file.resolvingSymlinksInPath().path, performanceChecks: false)
        func log(_ actions: [[String: Value]]) throws -> String? {
            var scenario = LoomScenario()
            scenario.actions = actions.map { .record($0) }
            let session = try LoomDeveloperSession(document, context: tools.context(for: scenario), registry: tools.registry, scenario: scenario, diagnostics: nil, recordCalls: true, trust: tools.trust)
            try session.playScenario()
            return session.view.runtime.value(of: "log")?.text
        }
        XCTAssertEqual(try log([["swipe": .list([.string("item-1"), .string("delete")])]]), "delete 1")
        XCTAssertEqual(try log([["move": .list([.string("item-0"), .int(3)])]]), "moved 0 3")
        XCTAssertEqual(try log([["scroll": .int(1500)], ["move": .list([.string("item-35"), .int(0)])]]), "moved 35 0")
        XCTAssertThrowsError(try log([["move": .list([.string("item-0"), .int(500)])]])) {
            XCTAssertEqual(String(describing: $0), "cannot move #item-0: index 500 is outside 0…199, where its row can move")
        }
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

    func testDiagnosticsRecordOnlyChangedRecordPatchesWithTheirPreviousValue() throws {
        let folder = try temporaryFolder()
        let screen = try write("record.loom", """
        state data = ["count": 1]
        Text(data.count)
        """, to: folder)
        let tools = LoomDeveloperTools()
        let diagnostics = LoomDiagnostics()
        var entries: [LoomDiagnostics.Entry] = []
        diagnostics.onEntry = { entries.append($0) }
        let document = try LoomCompiler.compile(String(contentsOf: screen, encoding: .utf8), prelude: tools.profile.prelude ?? "", libraries: tools.registry, trust: tools.trust, sourceID: screen.resolvingSymlinksInPath().path, performanceChecks: false)
        let scenario = LoomScenario()
        let session = try LoomDeveloperSession(document, context: tools.context(for: scenario), registry: tools.registry, scenario: scenario, diagnostics: diagnostics, recordCalls: true, trust: tools.trust)
        let runtime = session.view.runtime
        let slot = try XCTUnwrap(runtime.document.slot(named: "data"))
        XCTAssertFalse(runtime.set(slot: slot, .record(["count": .int(1)])))
        XCTAssertTrue(runtime.set(slot: slot, .record(["count": .int(2)])))
        XCTAssertEqual(entries.map(\.kind), ["state"])
        XCTAssertEqual(entries.first?.previous, .record(["count": .int(1)]))
        XCTAssertEqual(entries.first?.value, .record(["count": .int(2)]))
    }

    func testRecordingReleasesTheSessionRuntimeAndDiagnostics() throws {
        let folder = try temporaryFolder()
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
            let document = try LoomCompiler.compile(String(contentsOf: file, encoding: .utf8), prelude: tools.profile.prelude ?? "", libraries: tools.registry, trust: tools.trust, sourceID: file.resolvingSymlinksInPath().path, performanceChecks: false)
            let scenario = LoomScenario()
            let session = try LoomDeveloperSession(document, context: tools.context(for: scenario), registry: tools.registry, scenario: scenario, diagnostics: recorder, recordCalls: true, trust: tools.trust)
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
        let folder = try temporaryFolder()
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

    func testATestUsesTheRequestedTrust() throws {
        let folder = try temporaryFolder()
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
        let folder = try temporaryFolder()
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
        let demoDoc = try LoomCompiler.compile(String(contentsOf: demoScreen, encoding: .utf8), libraries: LoomLibraries.standard, sourceID: demoScreen.path)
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

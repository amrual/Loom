import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

final class OverrideHistoryTests: XCTestCase {
    let key = Data((0..<32).map { UInt8($0 &* 7 &+ 3) })
    var base = """
    state on = false
    VStack {
        Text("title")
        Text("one")
        Text("two")
        Text("three")
        Text("four")
        Text("five")
        Toggle(value: on)
    }
    """

    override func setUp() {
        super.setUp()
        LoomCompilation.useInProcessCompiler()
        LoomScreenResolver.lockedScreen = nil
        LoomScreenResolver.versioning = nil
    }

    override func tearDown() {
        LoomScreenResolver.versioning = nil
        LoomScreenResolver.lockedScreen = nil
        super.tearDown()
    }

    func testPreviewWithoutScenarioActionsDeliversZeroDelayMocks() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        base = "Text(\"a\")"
        let tools = LoomAgentTools(host: try host(root))
        var scenario = LoomScenario()
        scenario.libraries = ["time.now": .record(["value": 1, "publish": .list([.record(["value": 2])])])]
        let document = try LoomCompiler.compile("import time\nstate now = 0 from time.now(1)\nText(\"at \\(now)\").id(\"now\")", libraries: tools.host.overrideLibraries)
        let preview = try tools.preview(document, scenario, false)
        XCTAssertTrue("\(preview.rows)".contains("at 2"), "\(preview.rows)")
    }

    func testCompilerLocationsEnvelope() throws {
        let doc = try LoomCompiler.compile("component Badge() { Text(\"a\") }\nBadge()")
        let ranges = Data([0, 1, 2])
        let payload = try XCTUnwrap(doc.symbols).attaching(to: ranges)
        let decoded = try XCTUnwrap(LoomDebugSymbols.split(payload, nodes: doc.nodeCount))
        XCTAssertEqual(decoded.map, ranges)
        XCTAssertEqual(decoded.symbols?.calls, doc.symbols?.calls)
        XCTAssertNil(LoomDebugSymbols.split(payload.prefix(7), nodes: doc.nodeCount))
        XCTAssertNil(LoomDebugSymbols.split(payload, nodes: 0))
    }

    func testMockRecordingAndRedaction() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        base = """
        state title = "Amélie"
        Text(title).id("name")
        """
        let tools = LoomAgentTools(host: try host(root))
        let started = tools.call("loom_record_start", ["screen": "s"])
        XCTAssertEqual(started["mode"] as? String, "mock", "\(started)")
        XCTAssertEqual(started["frames"] as? Int, 1)
        let replay = tools.call("loom_replay", ["screen": "s", "anonymize": true])
        XCTAssertEqual(replay["matched"] as? Bool, true, "\(replay)")
        XCTAssertEqual(replay["geometryMatched"] as? Bool, true)
        XCTAssertEqual((replay["state"] as? [String: Any])?["title"] as? String, "xxxxxx")
        XCTAssertFalse(String(describing: replay).contains("Amélie"))
        XCTAssertNotNil(tools.call("loom_step", ["screen": "s", "direction": "back"])["error"])
        _ = tools.call("loom_record_stop", ["screen": "s", "discard": true])
        XCTAssertNotNil(tools.call("loom_replay", ["screen": "s"])["error"])
    }

    func testRecordingStopsOnDocumentReplacementEvenWithTheSameSlots() throws {
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let original = try LoomCompiler.compile("state title = \"first\"\nText(title)")
        let replacement = try LoomCompiler.compile("state title = \"second\"\nText(title).id(\"next\")")
        let session = try LoomDeveloperSession(original, context: context, registry: LoomLibraries(), scenario: LoomScenario(),
                                               diagnostics: nil, recordCalls: false)
        let trace = try LoomRecording(document: original, context: context, registry: LoomLibraries(), trust: .app, scenario: LoomScenario(), seconds: 2, live: true)
        try trace.attach(session.view)
        XCTAssertTrue(try trace.replay(0)["complete"] as? Bool == true)
        session.view.setFrameSize(CGSize(width: 320, height: 480))
        XCTAssertEqual(try trace.replay(1)["size"] as? [Double], [320, 480])
        session.view.reload(context: context, document: replacement)
        session.view.updateNow()
        XCTAssertEqual(trace.summary["recording"] as? Bool, false)
        XCTAssertThrowsError(try trace.replay(0))
    }

    func testRecordingRingAndReplay() throws {
        var now = 0.0
        let document = try LoomCompiler.compile("""
        state n = 1
        on advance() { n = n + 1 }
        Text(str(random(n, 100)))
        """)
        let trace = try LoomRecording(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), registry: LoomLibraries(),
                                      trust: .app, scenario: LoomScenario(), seconds: 1, live: false, clock: { now })
        let session = try LoomDeveloperSession(document, context: LoomUIContext(theme: .light, localize: { $0 }), registry: LoomLibraries(),
                                               scenario: LoomScenario(), diagnostics: nil, recordCalls: false, trace: trace.attach)
        for i in 1...3 {
            now = Double(i)
            session.view.runtime.handle("advance")
            session.view.updateNow()
        }
        XCTAssertEqual(trace.summary["frames"] as? Int, 2)
        let last = try trace.replay(1)
        XCTAssertEqual((last["state"] as? [String: Any])?["n"] as? Int, 4)
        XCTAssertTrue(String(describing: last["events"]).contains("seed"))
        XCTAssertTrue(String(describing: last["events"]).contains("input"))
        let prior = try trace.replay(direction: "back")
        XCTAssertEqual((prior["state"] as? [String: Any])?["n"] as? Int, 3)
        XCTAssertEqual(try trace.replay(direction: "forward")["matched"] as? Bool, true)
    }

    func testToolRejectsBrokenArguments() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        let tools = LoomAgentTools(host: try host(root))
        for arguments in ["{\"id\": ", "[1]", ""] {
            XCTAssertTrue(tools.callJSON("loom_version", arguments).contains("\"ok\" : false"), arguments)
        }
        XCTAssertTrue(tools.callJSON("loom_version", "{}").contains("\"ok\" : true"))
    }

    func testAutonomousLayoutTask() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        base = #"VStack(spacing: 3) { Text("Skin name").frame(width: 12).lineLimit(1).id("title") }"#
        let tools = LoomAgentTools(host: try host(root))
        var args: [String: Any] = ["screen": "s", "goal": "fix spacing", "budget": 2]
        args["variants"] = [["edits": [["op": "set", "element": "@VStack", "parameter": "spacing", "value": "bad()"]]]]
        args["budget"] = 1
        XCTAssertEqual(tools.call("loom_task", args)["stop"] as? String, "budget")
        XCTAssertEqual(try tools.host.history(id: "s").current, 0)
        args["budget"] = 3
        let reply = tools.call("loom_task", args)
        XCTAssertEqual(reply["stop"] as? String, "success", "\(reply)")
        XCTAssertEqual((reply["transcript"] as? [[String: Any]])?.count, 2)
        XCTAssertEqual(try tools.host.history(id: "s").current, 1)
        args["variants"] = nil
        XCTAssertEqual(tools.call("loom_task", args)["stop"] as? String, "satisfied")
        args["goal"] = "fix truncation"
        args["dry_run"] = true
        let trial = tools.call("loom_task", args)
        XCTAssertEqual(trial["stop"] as? String, "success", "\(trial)")
        XCTAssertEqual(try tools.host.history(id: "s").current, 1)
        args["dry_run"] = false
        args["tokens"] = 256
        args["variants"] = [["edits": [["op": "replace", "element": "title", "value": String(repeating: "a", count: 600)]]]]
        XCTAssertEqual(tools.call("loom_task", args)["stop"] as? String, "tokens")
        XCTAssertEqual(try tools.host.history(id: "s").current, 1)
    }

    func testExactEditsChooseACompleteCallAfterUnicode() throws {
        let source = #"HStack { Text("🦆") Text("before") }"#
        var matched = false
        let previous = LoomCompilation.editSource
        defer { LoomCompilation.editSource = previous }
        LoomCompilation.editSource = { source, fields in
            let result = try LoomElementSource.edit(source, fields)
            matched = fields["op"] == "replace"
            return result
        }
        let changed = try LoomPortableAST.apply([["old": #"Text("before")"#, "new": #"Text("after")"#]], to: source)
        XCTAssertTrue(matched)
        XCTAssertEqual(changed, #"HStack { Text("🦆") Text("after") }"#)
        XCTAssertEqual(try LoomPortableAST.apply([["old": "after", "new": "before"]], to: changed), source)
    }

    func testStructuralTransaction() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        base = "Text(\"old\").id(\"title\")"
        let tools = LoomAgentTools(host: try host(root))
        var edit = ["op": "set", "element": "title", "parameter": "0", "value": "undefined()"]
        XCTAssertNil(tools.call("loom_ast", ["id": "s", "edits": [edit]])["version"])
        XCTAssertEqual(tools.host.source(of: "s"), base)
        edit["value"] = "\"new\""
        let reply = tools.call("loom_ast", ["id": "s", "edits": [edit]])
        XCTAssertNotNil(reply["version"], "\(reply)")
        XCTAssertTrue(tools.host.source(of: "s")?.contains("new") == true)
    }

    func testPreviewSheetIsolatedVariants() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        base = "Text(\"first\").id(\"label\")"
        let tools = LoomAgentTools(host: try host(root))
        let variants: [[String: Any]] = [
            ["theme": "both", "width": 320, "height": 68],
            ["scale": 2, "width": 400, "height": 68, "edits": [["op": "set", "element": "label", "parameter": "0", "value": "\"second\""]]]
        ]
        let result = tools.call("loom_previews", ["screen": "s", "variants": variants])
        let reports = try XCTUnwrap(result["variants"] as? [[String: Any]], "\(result.keys)")
        XCTAssertEqual(reports.count, 3)
        XCTAssertTrue(String(describing: reports[2]["changes"]).contains("second"))
        let image = try XCTUnwrap((result["images"] as? [[String: String]])?.first?["base64"])
        XCTAssertTrue(image.hasPrefix("iVBOR"))
        XCTAssertEqual(tools.host.source(of: "s"), base)
        XCTAssertNotNil(tools.call("loom_previews", ["screen": "s", "variants": [["scale": 99]]])["error"])
    }

    func testPreviewSheetKeepsScenarioTheme() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        let file = root.appendingPathComponent("s.loom")
        try Data(#"{"scenarios": {"dark": {"theme": "dark"}}}"#.utf8).write(to: root.appendingPathComponent("s.mock.json"))
        let variants: [[String: Any]] = [
            ["scenario": "dark", "skin": "all"],
            ["scenario": "dark", "theme": "light"],
            ["scenario": "dark", "theme": "both"],
            [:]
        ]
        let candidates = try LoomPreviewSheet.candidates(variants, source: base, file: file, skins: ["custom"])
        XCTAssertEqual(candidates.map(\.scenario.theme), ["dark", "dark", "light", "light", "dark", "light"])
        XCTAssertEqual(candidates.map(\.label), [
            "builtin · dark", "custom · dark", "builtin · light", "builtin · light", "builtin · dark", "builtin · light"
        ])
        XCTAssertThrowsError(try LoomPreviewSheet.candidates([["theme": "sepia"]], source: base, file: file, skins: []))
    }

    func testFocusedGraph() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        base = """
        state active = false
        on flip() { active = !active }
        component Badge() { Text("hello") }
        Badge()
        """
        let tools = LoomAgentTools(host: try host(root, extra: ["another": "Text(\"Badge()\")"]), contracts: ["Badge"])
        let result = tools.call("loom_graph", ["query": "s"])
        XCTAssertEqual(result["contracts"] as? [String], ["Badge"], "\(result)")
        XCTAssertEqual(result["writes"] as? [String], ["active"])
        let users = tools.call("loom_graph", ["query": "Badge"])
        XCTAssertEqual((users["users"] as? [[String: Any]])?.compactMap { $0["screen"] as? String }, ["s"])
    }

    func testBudgetAndEditGate() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        let tools = LoomAgentTools(host: try host(root))
        let sidecar = root.appendingPathComponent("screens/s.budget.json")
        try #"{"firstFrameMs":0}"#.write(to: sidecar, atomically: true, encoding: .utf8)
        let result = tools.call("loom_budget", ["screen": "s"])
        XCTAssertEqual(result["passed"] as? Bool, false, "\(result)")
        XCTAssertEqual((result["measured"] as? [String: Double])?.count, 6)
        let edit = tools.call("loom_edit_screen", ["id": "s", "edits": [["old": "title", "new": "Title"]]])
        XCTAssertEqual(edit["installed"] as? Bool, false)
        XCTAssertEqual(try tools.host.history(id: "s").current, 0)
        try #"{"unknown":0}"#.write(to: sidecar, atomically: true, encoding: .utf8)
        XCTAssertEqual(tools.call("loom_budget", ["screen": "s"])["ok"] as? Bool, false)
    }

    func testDraftMovesOnlyCommitAfterSuccessfulWrite() throws {
        let cache = LoomDraftHistory()
        let file = tempDir().appendingPathComponent("draft.tgskin")
        let a = Data("a".utf8), b = Data("b".utf8)
        let params = ["component": "Label"]
        XCTAssertThrowsError(try cache.save(file, original: a, candidate: b, method: "skin_override", params: params) { throw LoomToolError("disk") })
        XCTAssertEqual(cache.report(file, original: a)["current"] as? Int, 0)
        _ = try cache.save(file, original: a, candidate: b, method: "skin_override", params: params) {}
        var focused = ""
        XCTAssertEqual(try cache.restore(file, original: b, method: "skin_undo", params: [:], probe: { focused = $0 + "." + $1 }), a)
        XCTAssertEqual(focused, "component.Label")
        XCTAssertThrowsError(try cache.save(file, original: b, candidate: b, method: "skin_undo", params: [:]) {})
        _ = try cache.save(file, original: b, candidate: a, method: "skin_undo", params: [:]) {}
        XCTAssertEqual(try cache.restore(file, original: a, method: "skin_redo", params: [:]), b)
        XCTAssertThrowsError(try cache.restore(file, original: Data("external".utf8), method: "skin_goto", params: ["version": "1"]))
        cache.remove(file)
        XCTAssertThrowsError(try cache.restore(file, original: a, method: "skin_redo", params: [:]))
    }

    func testSkinSamplesRejectNewTruncation() throws {
        let contract = LoomComponentContract(name: "Title", family: "test", version: 1, summary: "", parameters: [], events: [:], ids: [], roles: [], sample: "")
        let source = try LoomComponentContracts.probe(contract).0
        let samples = try [180, 12].map { width -> (Document, (LoomTheme) -> LoomUIContext) in
            let doc = try LoomCompiler.compile(source, prelude: "component Title() { VStack { Text(\"Skin name\").lineLimit(1).frame(width: \(width)) } }")
            return (doc, { LoomUIContext(theme: $0, localize: { $0 }) })
        }
        let result = try LoomPreviewCheck.compareSamples(samples, themes: [("Day", .light), ("Night", .dark)])
        XCTAssertEqual(result["passed"] as? Bool, false)
        let previews = try XCTUnwrap(result["previews"] as? [[String: Any]])
        XCTAssertEqual(previews.filter { ($0["newFindings"] as? [[String: Any]])?.isEmpty == false }.count, 2)
        XCTAssertEqual(previews.compactMap { ($0["budget"] as? [String: Any])?["measured"] }.count, 2)
    }

    func testRejectedTransactionDoesNotConsumeHistory() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        base = #"VStack { Text("Skin name").frame(width: 150).lineLimit(1).id("title") }"#
        let tools = LoomAgentTools(host: try host(root))
        let result = tools.call("loom_edit_screen", ["id": "s", "edits": [["old": "150", "new": "12"]]])
        XCTAssertEqual(result["installed"] as? Bool, false, "\(result)")
        XCTAssertEqual((result["transaction"] as? [String: Any])?["passed"] as? Bool, false)
        XCTAssertEqual(tools.host.source(of: "s"), base)
        XCTAssertEqual(try tools.host.history(id: "s").current, 0)
        try #"test "fixed" { expect(element("title").frame.width == 150) }"#.write(to: root.appendingPathComponent("screens/s.test.loom"), atomically: true, encoding: .utf8)
        let failed = tools.call("loom_edit_screen", ["id": "s", "edits": [["old": "150", "new": "160"]]])
        XCTAssertEqual((failed["transaction"] as? [String: Any])?["tests"] as? Int, 1, "\(failed)")
        XCTAssertEqual(tools.host.source(of: "s"), base)
    }

    func testUserDocumentsCannotOpenDirectPagesForInspection() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        base = #"Text("Clip me").id("title")"#
        let tools = LoomAgentTools(host: try host(root))
        let document = try LoomCompiler.compile(base)
        XCTAssertThrowsError(try tools.preview(document, LoomScenario(), false)) { error in
            XCTAssertEqual(String(describing: error), "Only app documents can open a direct page")
        }
        for name in ["loom_diff", "loom_tree", "loom_why", "loom_query", "loom_render"] {
            let reply = tools.call(name, ["id": "s", "screen": "s", "element": "title", "question": "why here", "selector": "kind=text", "version": 0])
            XCTAssertEqual(reply["ok"] as? Bool, false, name)
            XCTAssertEqual(reply["error"] as? String, "A user document cannot open a direct page", name)
        }
    }

    func testVisualHistory() throws {
        let root = tempDir()
        defer { try? FileManager.default.removeItem(at: root) }
        base = #"VStack { Text("🎨").color(.secondary).frame(width: 80).id("title") }"#
        let tools = LoomAgentTools(host: try host(root, grantsAppAccess: true))
        let edited = tools.call("loom_edit_screen", ["id": "s", "edits": [["old": "80", "new": "90"], ["old": "secondary", "new": "accent"]]])
        let change = try XCTUnwrap((edited["changes"] as? [[String: Any]])?.first, "\(edited)")
        XCTAssertNotNil(change["resized"])
        XCTAssertNotNil(change["recolored"])
        let restore = tools.call("loom_goto", ["id": "s", "version": 0, "element": "title", "property": "frame"])
        XCTAssertEqual(tools.host.source(of: "s"), base.replacingOccurrences(of: "secondary", with: "accent"), "\(restore)")
    }

    func host(_ root: URL, extra: [String: String] = [:], grantsAppAccess: Bool = false) throws -> LoomDirectoryHost {
        let screens = root.appendingPathComponent("screens")
        try FileManager.default.createDirectory(at: screens, withIntermediateDirectories: true)
        var bundled: [String: URL] = [:]
        for (id, text) in ["s": base].merging(extra, uniquingKeysWith: { _, new in new }) {
            let url = screens.appendingPathComponent(id + ".loom")
            try text.write(to: url, atomically: true, encoding: .utf8)
            bundled[id] = url
        }
        return LoomDirectoryHost(bundled: { bundled }, overrides: root.appendingPathComponent("overrides"), renderDirectory: root.appendingPathComponent("renders"), prelude: nil,
                                 context: { LoomUIContext(theme: .light, localize: { $0 }) }, signer: LoomOverrideSigner { [key] in key }, requireSignatures: true, grantsAppAccess: grantsAppAccess)
    }

    func edit(_ tools: LoomAgentTools, _ old: String, _ new: String, _ request: String, id: String = "s") -> [String: Any] {
        tools.call("loom_edit_screen", ["id": id, "edits": [["old": old, "new": new]], "request": request])
    }

    func testResultsMatchTheContractShapes() throws {
        let host = try host(tempDir())
        let tools = LoomAgentTools(host: host)
        let move: Set<String> = ["diff", "version", "versions", "canUndo", "canRedo"]
        func keys(_ result: [String: Any]) -> Set<String> { Set(result.keys).subtracting(["ok"]) }
        func check(_ result: [String: Any], _ label: String) {
            XCTAssertEqual(result["ok"] as? Bool, true, "\(label): \(result)")
            XCTAssertEqual(keys(result), ["edit", "write"].contains(label) ? move.union(["changes", "transaction", "findings"]) : move, label)
            XCTAssertNotNil(result["diff"] as? String, label)
            XCTAssertNotNil(result["version"] as? Int, label)
            XCTAssertNotNil(result["versions"] as? Int, label)
            XCTAssertNotNil(result["canUndo"] as? Bool, label)
            XCTAssertNotNil(result["canRedo"] as? Bool, label)
        }
        check(edit(tools, "Text(\"one\")", "Text(\"1\")", "a"), "edit")
        check(tools.call("loom_write_screen", ["id": "s", "source": base.replacingOccurrences(of: "Text(\"two\")", with: "Text(\"2\")"), "request": "b"]), "write")
        check(tools.call("loom_undo", ["id": "s"]), "undo")
        check(tools.call("loom_redo", ["id": "s", "steps": 1]), "redo")
        check(tools.call("loom_goto", ["id": "s", "version": 1]), "goto")
        check(tools.call("loom_revert_screen", ["id": "s"]), "revert")
        check(tools.call("loom_write_components", ["source": "component Badge(n) { Text(\"#\\(n)\") }", "request": "a badge"]), "components")
        check(tools.call("loom_revert_components", [:]), "revert components")
        check(tools.call("loom_redo", ["id": "components"]), "redo components")
        let history = tools.call("loom_history", ["id": "s"])
        XCTAssertEqual(keys(history), ["current", "versions"])
        for entry in try XCTUnwrap(history["versions"] as? [[String: Any]]) {
            XCTAssertEqual(Set(entry.keys), ["version", "request", "date", "summary"])
            XCTAssertNotNil(entry["date"] as? String)
        }
        let json = tools.callJSON("loom_undo", "{\"id\": \"components\"}")
        let decoded = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
        XCTAssertEqual(keys(decoded), move, json)
        let dry = tools.call("loom_edit_screen", ["id": "s", "edits": [["old": "Text(\"three\")", "new": "Text(\"3\")"]], "dry_run": true])
        XCTAssertEqual(dry["installed"] as? Bool, false)
    }

    func testLockedAndSensitiveScreensRefuseHistoryMoves() throws {
        let sensitive = "meta sensitive = true\nstate on = false\nText(\"secret\")"
        let host = try host(tempDir(), extra: ["auth.code": base, "pay": sensitive])
        LoomScreenResolver.lockedScreen = { $0.hasPrefix("auth.") }
        let tools = LoomAgentTools(host: host)
        for name in ["loom_undo", "loom_redo", "loom_history"] {
            let locked = tools.call(name, ["id": "auth.code"])
            XCTAssertEqual(locked["ok"] as? Bool, false, "\(name): \(locked)")
            let refused = tools.call(name, ["id": "pay"])
            XCTAssertEqual(refused["ok"] as? Bool, false, "\(name): \(refused)")
        }
        XCTAssertEqual(tools.call("loom_goto", ["id": "pay", "version": 0])["ok"] as? Bool, false)
        let write = tools.call("loom_write_screen", ["id": "pay", "source": sensitive + "\nText(\"x\")"])
        XCTAssertEqual(write["ok"] as? Bool, false, "\(write)")
    }
}

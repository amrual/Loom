import Foundation
import XCTest
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomDesktop) @testable import LoomTools

final class ContractAndRecordingPortableTests: XCTestCase {
    func testPortableRecordingTraceValidationRingEvictionReplayAndExport() throws {
        let sensitive = try LoomCompiler.compile("""
        meta sensitive = true
        Text("Secret")
        """)
        XCTAssertThrowsError(try LoomRecordingTrace<Int>(document: sensitive, seconds: 10, live: false))

        let document = try LoomCompiler.compile("""
        state n = 1
        state label = "Alice"
        on advance() { n = n + 1; label = "Bob" }
        Text(label).id("name")
        """)
        XCTAssertThrowsError(try LoomRecordingTrace<Int>(document: document, seconds: 0, live: false))
        XCTAssertThrowsError(try LoomRecordingTrace<Int>(document: document, seconds: 61, live: false))

        var now = 0.0
        let trace = try LoomRecordingTrace<Int>(document: document, seconds: 1, live: false, clock: { now })
        let session = try LoomDeveloperSession(document, context: LoomDeveloperTools().context(for: LoomScenario()), registry: .standard, scenario: LoomScenario(),
                                              diagnostics: nil, recordCalls: false, frame: CGRect(x: 0, y: 0, width: 320, height: 240))
        let runtime = session.runtime
        try trace.attach(to: runtime)
        XCTAssertTrue(trace.isAttached(to: runtime))
        XCTAssertThrowsError(try trace.attach(to: runtime))

        func rows(for label: String) -> [[String: Any]] {
            [["kind": "text", "id": "name", "text": label, "depth": 0, "frame": [0, 0, 120, 20]]]
        }

        for step in 1...3 {
            now = Double(step)
            runtime.handle("advance")
            session.update()
            trace.capture(size: CGSize(width: 320, height: 240), slots: runtime.slots, scroll: step, scrollKey: nil, rows: rows(for: "Bob"))
        }
        XCTAssertEqual(trace.frames.count, 2)
        trace.detach()
        XCTAssertFalse(trace.isAttached(to: runtime))

        let last = try trace.replay(index: -1, anonymize: false, recording: false) { _, state in
            let text = state["label"]?.asString ?? ""
            return (rows(for: text), rows(for: text))
        }
        XCTAssertEqual(last["step"] as? Int, 1)
        XCTAssertEqual(last["matched"] as? Bool, true)
        XCTAssertEqual(last["geometryMatched"] as? Bool, true)
        XCTAssertEqual(last["complete"] as? Bool, true)
        XCTAssertEqual((last["state"] as? [String: Any])?["n"] as? Int, 4)
        XCTAssertEqual((last["state"] as? [String: Any])?["label"] as? String, "Bob")

        let prior = try trace.replay(direction: "back", anonymize: true, recording: false) { _, state in
            let text = state["label"]?.asString ?? ""
            return (rows(for: text), rows(for: text))
        }
        XCTAssertEqual(prior["step"] as? Int, 0)
        XCTAssertEqual(prior["anonymized"] as? Bool, true)
        XCTAssertEqual((prior["state"] as? [String: Any])?["label"] as? String, "xxx")
        let tree = try XCTUnwrap(prior["tree"] as? [[String: Any]])
        XCTAssertEqual(Set(tree.first?.keys.map { $0 } ?? []), ["kind", "frame", "depth"])

        let tempDir = try temporaryFolder()
        let exportedPath = try trace.export(to: tempDir)
        let exported = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: exportedPath))) as? [String: Any])
        XCTAssertEqual(exported["anonymized"] as? Bool, true)
        XCTAssertEqual((exported["steps"] as? [[String: Any]])?.count, 2)
    }

    func testSharedContractsValidationRecordingAndPreviewAssembly() throws {
        let dir = try temporaryFolder()

        try Data(#"{"name":"Kit","contracts":"versioned.json","libraries":[]}"#.utf8).write(to: dir.appendingPathComponent(LoomHostProfileFile.fileName))
        try Data(#"{"version":1,"contracts":{"Btn":{"component":"RealBtn","family":"test","version":1,"summary":"","parameters":[],"events":{},"ids":[],"roles":[],"sample":""}}}"#.utf8).write(to: dir.appendingPathComponent("versioned.json"))
        let loaded = try LoomHostProfileFile.load(dir)
        XCTAssertEqual(loaded.previewContracts["Btn"]?.name, "RealBtn")
        XCTAssertEqual(loaded.contractNames, ["Btn"])

        let doc = try LoomCompiler.compile(#"""
        state n = 0
        on bump() { n = n + 1 }
        Text("\(n)").id("count")
        """#)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: doc, trust: .app))
        LoomTestState.disableTimers(on: runtime)
        XCTAssertNil(runtime.developerTimerClock?(.after, 1.0, {}))
        XCTAssertNil(runtime.developerAwaitClock?(1.0, {}))

        let registry = LoomLibraries()
        registry.declare(LoomLibrary(name: "demo", summary: "", functions: [LoomFunction("ping", [], kind: .action, summary: "")]))
        var fired = false
        registry.implementAction("demo.ping") { _, _ in fired = true }
        let actionDoc = try LoomCompiler.compile("import demo\nButton(\"Go\") { demo.ping() }", libraries: registry)
        let stubbed = LoomLibraries().merged(with: registry)
        LoomTestState.stubActions(in: stubbed, for: actionDoc, registry: registry)
        stubbed.callAction("demo.ping", [], LoomCall(send: { _, _ in }))
        XCTAssertFalse(fired)

        let trace = try LoomRecordingTrace<Int>(document: doc, seconds: 30, live: false)
        let recSession = try LoomDeveloperSession(doc, context: LoomDeveloperTools().context(for: LoomScenario()), registry: .standard, scenario: LoomScenario(),
                                                 diagnostics: nil, recordCalls: false, frame: CGRect(x: 0, y: 0, width: 240, height: 120))
        try trace.attach(to: recSession.runtime)
        trace.capture(size: CGSize(width: 200, height: 100), slots: recSession.runtime.slots, scroll: nil, scrollKey: nil, rows: [["kind": "text", "id": "count", "text": "0", "depth": 0, "frame": [0, 0, 40, 20]]])
        trace.detach()
        let replayed = try trace.replay(index: -1, recording: false) { _, _ in
            ([["kind": "text", "id": "count", "text": "0", "depth": 0, "frame": [0, 0, 40, 20]]], [["kind": "text", "id": "count", "frame": [0, 0, 40, 20], "depth": 0]])
        }
        XCTAssertEqual(replayed["matched"] as? Bool, true)
    }
}

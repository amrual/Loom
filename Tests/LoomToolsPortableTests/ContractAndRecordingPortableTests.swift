import Foundation
import XCTest
import LoomCompiler
@_spi(LoomTools) import LoomCore
@_spi(LoomDesktop) @testable import LoomTools

final class ContractAndRecordingPortableTests: XCTestCase {
    func testSharedContractsValidationRecordingAndPreviewAssembly() throws {
        let dir = try temporaryFolder()

        try Data(#"{"name":"Kit","contracts":"versioned.json","libraries":[]}"#.utf8).write(to: dir.appendingPathComponent(LoomHostProfileFile.fileName))
        try Data(#"{"version":1,"contracts":{"Btn":{"component":"RealBtn","family":"test","version":1,"summary":"","parameters":[],"events":{},"ids":[],"roles":[],"sample":""}}}"#.utf8).write(to: dir.appendingPathComponent("versioned.json"))
        let loaded = try LoomHostProfileFile.load(dir)
        XCTAssertEqual(loaded.previewContracts["Btn"]?.name, "RealBtn")
        XCTAssertEqual(loaded.contractNames, ["Btn"])

        let written = try temporaryFolder()
        try LoomHostProfileFile.write(loaded, to: written)
        XCTAssertEqual(try LoomHostProfileFile.load(written).previewContracts["Btn"]?.name, "RealBtn")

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
        XCTAssertThrowsError(try trace.attach(to: recSession.runtime))
        trace.capture(size: CGSize(width: 200, height: 100), slots: recSession.runtime.slots, scroll: nil, scrollKey: nil, rows: [["kind": "text", "id": "count", "text": "0", "depth": 0, "frame": [0, 0, 40, 20]]])
        trace.detach()
        let replayed = try trace.replay(index: -1, recording: false) { _, _ in
            ([["kind": "text", "id": "count", "text": "0", "depth": 0, "frame": [0, 0, 40, 20]]], [["kind": "text", "id": "count", "frame": [0, 0, 40, 20], "depth": 0]])
        }
        XCTAssertEqual(replayed["matched"] as? Bool, true)
    }
}

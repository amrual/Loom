import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

final class OverrideReconcilerTests: XCTestCase {
    let key = Data((0..<32).map { UInt8($0 &* 5 &+ 1) })
    var build = "100"
    var abi = String(repeating: "a", count: 64)
    var bases: [String: String] = [:]

    let v1 = """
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
        LoomCompilation.useCompiler { _ in nil }
        build = "100"
        abi = String(repeating: "a", count: 64)
        bases = ["s": v1]
        refreshVersioning()
    }

    override func tearDown() {
        LoomScreenResolver.versioning = nil
        super.tearDown()
    }

    func refreshVersioning() {
        LoomScreenResolver.versioning = LoomOverrideVersioning(flavour: "beta", build: build, abi: abi)
    }

    func tempDir() -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("loom-versions-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    func resolver(_ dir: URL) -> LoomScreenResolver {
        let signer = LoomOverrideSigner { [key] in key }
        return LoomScreenResolver(directory: dir, prelude: nil, signer: signer, requireSignatures: true)
    }

    func reconciler(_ resolver: LoomScreenResolver) -> LoomOverrideReconciler {
        LoomOverrideReconciler(resolver: resolver, baseSource: { [unowned self] in self.bases[$0] }, bundledDocument: { [unowned self] id in
            self.bases[id].flatMap { try? LoomCompiler.compile($0) }
        })
    }

    func bundled(_ id: String = "s") throws -> Document { try LoomCompiler.compile(bases[id] ?? v1) }

    func shown(_ resolver: LoomScreenResolver, _ id: String = "s") throws -> Bool {
        if case .override = resolver.resolve(id: id, bundled: try bundled(id)).1 { return true }
        return false
    }

    func mine(_ base: String) -> String { base.replacingOccurrences(of: "Text(\"title\")", with: "Text(\"my title\")") }

    func testCleanMergeIsReapplied() throws {
        let dir = tempDir()
        let resolver = resolver(dir)
        try resolver.writeOverride(id: "s", source: mine(v1), request: "rename the title", baseSource: v1)
        let reconciler = reconciler(resolver)
        XCTAssertEqual(reconciler.reconcile(id: "s"), "current")
        XCTAssertTrue(reconciler.staleIDs().isEmpty)
        let v2 = v1.replacingOccurrences(of: "Text(\"five\")", with: "Text(\"five, fixed\")")
        bases["s"] = v2
        build = "101"
        refreshVersioning()
        XCTAssertFalse(try shown(resolver))
        XCTAssertEqual(reconciler.staleIDs(), ["s"])
        XCTAssertEqual(reconciler.reconcile(), ["s": "reapplied"])
        XCTAssertTrue(reconciler.staleIDs().isEmpty)
        let merged = try XCTUnwrap(resolver.activeOverrideSource(id: "s"))
        XCTAssertEqual(merged, mine(v2))
        let record = try XCTUnwrap(resolver.record(id: "s"))
        XCTAssertEqual(record.state, .reapplied)
        XCTAssertEqual((record.json["base"] as? [String: Any])?["build"] as? String, "101")
        XCTAssertEqual(record.request, "rename the title")
        XCTAssertEqual(record.json["baseSource"] as? String, LoomOverrideRecord.sha256(v2))
        XCTAssertTrue(try shown(resolver))
        XCTAssertEqual(reconciler.reconcile(id: "s"), "current")
    }

    func testABIChangeThatBreaksTheChangeQueuesARedo() throws {
        let dir = tempDir()
        let resolver = resolver(dir)
        let ours = v1.replacingOccurrences(of: "Text(\"title\")", with: "Text(\"title \\(on)\")")
        try resolver.writeOverride(id: "s", source: ours, baseSource: v1)
        let v2 = v1.replacingOccurrences(of: "state on = false", with: "state on = false\nstate count = 0")
        bases["s"] = v2
        abi = String(repeating: "e", count: 64)
        refreshVersioning()
        let reconciler = reconciler(resolver)
        XCTAssertEqual(reconciler.reconcile(id: "s"), "reapplied", "a new state slot merges cleanly")
        XCTAssertTrue(resolver.activeOverrideSource(id: "s")?.contains("state count = 0") == true)

        bases["s"] = v2.replacingOccurrences(of: "state on = false", with: "state enabled = false").replacingOccurrences(of: "Toggle(value: on)", with: "Toggle(value: enabled)")
        abi = String(repeating: "f", count: 64)
        refreshVersioning()
        let outcome = reconciler.reconcile(id: "s")
        XCTAssertTrue(outcome.hasPrefix("pending: ") && outcome.contains("fails the checks"), outcome)
        XCTAssertFalse(try shown(resolver))
    }

    func testConflictQueuesARedoAndTheRedoCompletesIt() throws {
        let dir = tempDir()
        let resolver = resolver(dir)
        try resolver.writeOverride(id: "s", source: mine(v1), request: "rename the title", baseSource: v1)
        let v2 = v1.replacingOccurrences(of: "Text(\"title\")", with: "Text(\"Title\")")
        bases["s"] = v2
        build = "101"
        refreshVersioning()
        let reconciler = reconciler(resolver)
        let outcome = reconciler.reconcile(id: "s")
        XCTAssertTrue(outcome.hasPrefix("pending: ") && outcome.contains("conflicts"), outcome)
        XCTAssertFalse(try shown(resolver))
        XCTAssertEqual(reconciler.reconcile(id: "s"), outcome)
        let queued = reconciler.pending()
        XCTAssertEqual(queued.map { $0.id }, ["s"])
        XCTAssertEqual(queued.first?.request, "rename the title")
        XCTAssertEqual((queued.first?.json["base"] as? [String: Any])?["build"] as? String, "100")

        reconciler.markRedoRequested(id: "s")
        XCTAssertEqual(resolver.record(id: "s")?.json["attempts"] as? Int, 1)
        XCTAssertNotNil(resolver.record(id: "s")?.redoRequested)

        try reconciler.markFailed(id: "s", reason: "could not find the title")
        XCTAssertEqual(resolver.record(id: "s")?.state, .failed)
        XCTAssertEqual(reconciler.reconcile(id: "s"), "failed: could not find the title")
        XCTAssertTrue(reconciler.pending().isEmpty)
        try reconciler.retry(id: "s")
        XCTAssertEqual(reconciler.pending().map { $0.id }, ["s"])

        let redone = v2.replacingOccurrences(of: "Text(\"Title\")", with: "Text(\"my title\")")
        try resolver.writeOverride(id: "s", source: redone, request: "rename the title", baseSource: v2)
        let record = try XCTUnwrap(resolver.record(id: "s"))
        XCTAssertEqual(record.state, .current)
        XCTAssertEqual(record.json["attempts"] as? Int, 0)
        XCTAssertEqual(record.request, "rename the title")
        XCTAssertEqual((record.json["base"] as? [String: Any])?["build"] as? String, "101")
        XCTAssertTrue(try shown(resolver))
        XCTAssertTrue(reconciler.pending().isEmpty)
    }
}

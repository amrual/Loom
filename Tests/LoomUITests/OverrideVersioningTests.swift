import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

final class OverrideVersioningTests: XCTestCase {
    let key = Data((0..<32).map { UInt8($0 &* 5 &+ 1) })
    var build = "100"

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
        LoomCompilation.useInProcessCompiler()
        build = "100"
        refreshVersioning()
    }

    override func tearDown() {
        LoomScreenResolver.versioning = nil
        LoomScreenResolver.lockedScreen = nil
        super.tearDown()
    }

    func refreshVersioning() {
        LoomScreenResolver.versioning = LoomOverrideVersioning(flavour: "beta", build: build, abi: String(repeating: "a", count: 64))
    }

    func mine(_ base: String) -> String { base.replacingOccurrences(of: "Text(\"title\")", with: "Text(\"my title\")") }

    func testSignatureSidecarWithANonASCIICharacterIsRejected() {
        let sidecar = Data((String(repeating: "0", count: 62) + "é\n").utf8)
        XCTAssertNil(LoomOverrideSigner.decode(sidecar))
        XCTAssertEqual(LoomOverrideSigner { [key] in key }.verify(fileName: "s.loom", data: Data(), sidecar: sidecar), .mismatch)
    }

    func testAgentWriteReloadsWithBaselineImportsAndHonoursSignedSibling() throws {
        let dir = tempDir()
        let screens = tempDir()
        defer {
            try? FileManager.default.removeItem(at: dir)
            try? FileManager.default.removeItem(at: screens)
        }
        let base = screens.appendingPathComponent("s.loom")
        let part = "import \"./label.loom\"\ncomponent Row { Text(label) }"
        let label = "let label = \"Baseline\""
        let source = "import \"./parts.loom\"\nstate count = 0\nRow()"
        try source.write(to: base, atomically: true, encoding: .utf8)
        try part.write(to: screens.appendingPathComponent("parts.loom"), atomically: true, encoding: .utf8)
        try label.write(to: screens.appendingPathComponent("label.loom"), atomically: true, encoding: .utf8)
        func host() -> LoomDirectoryHost {
            LoomDirectoryHost(bundled: { ["s": base] }, overrides: dir, renderDirectory: dir, prelude: nil,
                              context: { LoomUIContext(theme: .light, localize: { $0 }) },
                              signer: LoomOverrideSigner { [key] in key }, requireSignatures: true)
        }
        let edited = source.replacingOccurrences(of: "count = 0", with: "count = 1")
        let written = LoomAgentTools(host: host()).call("loom_write_screen", ["id": "s", "source": edited])
        XCTAssertEqual(written["ok"] as? Bool, true, "\(written)")
        let fresh = host()
        let bundled = try XCTUnwrap(fresh.bundledDocument(of: "s"))
        let origin = LoomScreenOrigin.override(dir.appendingPathComponent("s.loom"))
        XCTAssertEqual(fresh.resolver.resolve(id: "s", bundled: bundled).1, origin)
        let sibling = dir.appendingPathComponent("label.loom")
        XCTAssertFalse(FileManager.default.fileExists(atPath: sibling.path))
        let custom = Data("let label = \"Custom\"".utf8)
        try custom.write(to: sibling)
        guard case .rejectedOverride = fresh.resolver.resolve(id: "s", bundled: bundled).1 else {
            return XCTFail("an unsigned override module must fail validation")
        }
        let signature = try XCTUnwrap(fresh.resolver.signer?.signature(fileName: "label.loom", data: custom))
        try LoomOverrideSigner.encode(signature).write(to: LoomScreenResolver.signatureURL(sibling))
        let result = fresh.resolver.resolve(id: "s", bundled: bundled)
        XCTAssertEqual(result.1, origin)
        XCTAssertTrue(result.0.encoded().range(of: Data("Custom".utf8)) != nil)
    }

    func testAgentToolsRecordTheRequestAndReportVersions() throws {
        let dir = tempDir()
        let screens = tempDir()
        let base = screens.appendingPathComponent("s.loom")
        try v1.write(to: base, atomically: true, encoding: .utf8)
        let host = LoomDirectoryHost(bundled: { ["s": base] }, overrides: dir, renderDirectory: tempDir(), prelude: nil,
                                     context: { LoomUIContext(theme: .light, localize: { $0 }) }, signer: LoomOverrideSigner { [key] in key }, requireSignatures: true)
        let tools = LoomAgentTools(host: host)
        let written = tools.call("loom_write_screen", ["id": "s", "source": mine(v1), "request": "rename the title"])
        XCTAssertEqual(written["version"] as? Int, 1, "\(written)")
        let report = tools.call("loom_version", [:])
        XCTAssertEqual(report["flavour"] as? String, "beta")
        XCTAssertEqual(report["build"] as? String, "100")
        let changes = try XCTUnwrap(report["changes"] as? [[String: Any]])
        XCTAssertEqual(changes.first?["state"] as? String, "current")
        XCTAssertEqual(changes.first?["request"] as? String, "rename the title")
        XCTAssertEqual(changes.first?["shown"] as? Bool, true)
        XCTAssertEqual(tools.call("loom_read_screen", ["id": "s"])["source"] as? String, mine(v1))

        let v2 = v1.replacingOccurrences(of: "Text(\"title\")", with: "Text(\"Title\")")
        try v2.write(to: base, atomically: true, encoding: .utf8)
        build = "101"
        refreshVersioning()
        XCTAssertEqual(tools.call("loom_read_screen", ["id": "s"])["source"] as? String, v2, "a stale change is not what the agent reads")
        XCTAssertTrue(host.reconciler.reconcile(id: "s").hasPrefix("pending: "))
        XCTAssertEqual(host.screens().first?.origin, "bundled, change waiting to be redone")
        let pending = try XCTUnwrap(tools.call("loom_pending_changes", [:])["changes"] as? [[String: Any]])
        XCTAssertEqual(pending.first?["id"] as? String, "s")
        XCTAssertEqual(pending.first?["request"] as? String, "rename the title")
        XCTAssertTrue((pending.first?["diff"] as? String)?.contains("+    Text(\"my title\")") == true)
        XCTAssertEqual(pending.first.map { Set($0.keys) }, ["id", "state", "request", "reason", "changed", "made", "base", "baseNow", "diff"])
        XCTAssertEqual((pending.first?["base"] as? [String: Any])?["build"] as? String, "100")
        XCTAssertEqual((pending.first?["baseNow"] as? [String: Any])?["build"] as? String, "101")
        let failed = try XCTUnwrap(tools.call("loom_pending_changes", ["failed": "s", "reason": "no title"])["changes"] as? [[String: Any]])
        XCTAssertEqual(failed.first?["state"] as? String, "failed")
        try FileManager.default.removeItem(at: base)
        XCTAssertThrowsError(try host.writeScreen(id: "s", source: mine(v2), request: "", from: nil)) { XCTAssertEqual("\($0)", "no baseline source for s") }
    }
}

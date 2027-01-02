import XCTest
@testable import LoomCore
import LoomCompiler
import LoomBridge

final class PageScopeTests: XCTestCase, LoomRuntimeDelegate {
    func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) {}
    func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) { runtime.flush() }

    func testHeadlessPageReadsTheUpdatedTreeAndCallsItsLibrary() throws {
        let libs = LoomLibraries([LoomLibrary(name: "api", summary: "", functions: [LoomFunction("save", ["value"], kind: .action, summary: "")])])
        var saved: [Value] = []
        libs.implementAction("api.save") { args, call in XCTAssertTrue(call.origin === self); saved += args }
        let doc = try LoomCompiler.compile("import api\nstate n = 1\nText(str(n)).id(\"label\")\non add() { n += 1; api.save(n) }", libraries: libs, trust: .app)
        XCTAssertNil(LoomHeadlessPage.open(document: doc, libraries: libs, trust: .app, defaultAwaitTimeout: 0))
        let page = try XCTUnwrap(LoomHeadlessPage.open(document: doc, initialState: ["n": 5], libraries: libs, trust: .app, defaultAwaitTimeout: 2))
        page.delegate = self
        XCTAssertEqual(LoomInputLookup.element(id: "label", in: page.root)?.style.text, "5")
        XCTAssertTrue(page.handle("add"))
        XCTAssertEqual(LoomInputLookup.element(id: "label", in: page.root)?.style.text, "6")
        XCTAssertEqual(saved, [try XCTUnwrap(page.value(of: "n"))])
    }

    func testTargetConnectsOnlyTheCurrentActionsAndBinding() throws {
        let header: [UInt8] = [NodeKind.textField.rawValue, 2, 0, 0, 0]
        let binding: [UInt8] = [37, 64, 3, 8, 0, 0, 0, 0, 0, 0, 0]
        var reader = LoomRustReader(header + binding + [36, 128, 3, 7, 0, 0, 0, 0, 0, 0, 0])
        let target = try XCTUnwrap(reader.target(Document(), 0, nil, true, locals: []))
        XCTAssertEqual([target.style.binding, target.style.onChange, target.style.onTap], [8, 7, nil])
        var invalid = LoomRustReader(header + binding + [36, 128, 3, 0, 0, 0, 128, 0, 0, 0, 0])
        XCTAssertNil(invalid.target(Document(), 0, target, true, locals: []))
        XCTAssertEqual(target.style.onChange, 7)
    }

    func testHostEffectsAreValidatedBeforeTargetReuse() throws {
        let header: [UInt8] = [NodeKind.rect.rawValue, 1, 0, 0, 0, 254, 63]
        var reader = LoomRustReader(header + [23])
        let target = try XCTUnwrap(reader.target(Document(), 0, nil, true, locals: []))
        XCTAssertTrue(target.style.hasSurface)
        XCTAssertTrue(target.style.hasBody)
        XCTAssertFalse(target.style.hasPhysics)
        XCTAssertFalse(target.storedStyle.isPlainLeaf)
        XCTAssertTrue(target.storedStyle.needsLayer)
        for bytes: [UInt8] in [[], [0], [64], [255]] {
            var invalid = LoomRustReader(header + bytes)
            XCTAssertNil(invalid.target(Document(), 0, target, true, locals: []))
            XCTAssertTrue(target.style.hasBody)
        }
    }

    func testRejectedInputDoesNotPublishPanelPlacement() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile("Scene3D(camera: .perspective) { Panel3D(.texture, width: 2) { Rect() } }"), trust: .app)
        let page = try XCTUnwrap(runtime.pageSession)
        let panel = try XCTUnwrap(runtime.root.children.first)
        let id = try XCTUnwrap(page.projectedInstance(of: panel))
        let original = panel.style.transform
        func bytes(_ value: UInt64) -> [UInt8] {
            stride(from: 0, to: 64, by: 8).map { UInt8(truncatingIfNeeded: value >> $0) }
        }
        let matrix = [1.0, 0, 0, 1, 700, 400].flatMap { bytes($0.bitPattern) }
        for count: UInt8 in [2, 1] {
            var packet = Array("LPU1".utf8) + [count, 0, 0, 0] + bytes(id) + [6, 0, 0, 0] + matrix
            if count == 1 { packet.append(3) }
            packet += [4, 0, 0, 128]
            XCTAssertFalse(page.acceptInput(&packet, events: []))
            XCTAssertEqual(panel.style.transform, original)
            XCTAssertEqual(page.failure as? LoomPageFailure, .invalid)
        }
    }

    func testMalformedEffectsDoNotPublishChanges() throws {
        let runtime = LoomRustSession(document: try LoomCompiler.compile("state n = 0\nRect()"), trust: .app)
        let page = try XCTUnwrap(runtime.pageSession)
        page.dirty = false
        var reader = LoomRustReader([0,0,0,0, 0,0,0,0,0,0,240,127, 1,0,0,0, 0,0,0,0, 1,0,0,0, 3])
        XCTAssertNil(page.deliver(&reader, nil, [], nil))
        XCTAssertEqual(page.failure as? LoomPageFailure, .invalid)
        var packet: [UInt8] = [0,0,0,0, 3, 4,0,0,0]
        XCTAssertFalse(page.acceptInput(&packet, events: []))
        XCTAssertEqual(packet, [0,0,0,0, 3, 4,0,0,0])
        XCTAssertFalse(page.dirty)
    }
}

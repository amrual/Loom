import XCTest
import LoomCompiler
@testable import LoomCore

final class DocumentFactsTests: XCTestCase {
    func testTheNodeCountOfADecodedDocumentComesFromTheDecoder() throws {
        var document = try LoomCompiler.compile(#"VStack { Text("a") HStack { Rect() } }"#)
        XCTAssertEqual(document.nodeCount, document.nodes.count)
        var decoded = try Document(data: document.encoded())
        XCTAssertEqual(decoded.nodeFacts.flags.count, decoded.nodes.count)
        XCTAssertEqual(decoded.nodeCount, decoded.nodes.count)
        XCTAssertFalse(decoded.usesModelAssets)
        decoded.nodes.append(decoded.nodes[0])
        XCTAssertEqual(decoded.nodeCount, decoded.nodes.count)
        document.nodes = []
        XCTAssertEqual(document.nodeCount, 0)
    }

    func testADecodedDocumentSaysWhatOlderEnginesDontHave() throws {
        let plain = try Document(data: LoomCompiler.compile(#"VStack { Text("a") }"#).encoded())
        XCTAssertEqual(plain.engineFeatures, [])
        var document = try Document(data: LoomCompiler.compile(##"Scene3D(background: "#000") { Model("dog.glb").materialColors(["hood": "#111111"]) }.frame(height: 100)"##).encoded())
        XCTAssertEqual(document.engineFeatures.last, LoomEngineFeature(version: "1.9.0", name: "Model .materialColors"))
        document.functions = ["plugin.pay"]
        XCTAssertTrue(document.engineFeatures.contains(LoomEngineFeature(version: "1.9.0", name: "plugin.pay")))
    }

    func testChangingAHandlerRefreshesDecodedEngineFeatures() throws {
        let source = """
        state count = 0
        on turn() { count += 1 }
        Rect()
        """
        var document = try Document(data: LoomCompiler.compile(source).encoded())
        let composer = LoomEngineFeature(version: "1.3.0", name: "on composerInput or on composerCommand")
        XCTAssertFalse(document.engineFeatures.contains(composer))
        document.handlers[0].name = "composerInput"
        XCTAssertTrue(document.engineFeatures.contains(composer))
        document.handlers.removeAll()
        XCTAssertFalse(document.engineFeatures.contains(composer))
    }

    func testAHostAsksForTheFieldsAndTheOnlyEventOfAnAction() throws {
        let document = try LoomCompiler.compile("""
        state peer = [:]
        VStack {
            Text("\\(peer.title) \\(peer.photo.width)").onTap { emit("menu", 1) }
            Text("two").onTap { emit("open") emit("close") }
        }
        """)
        XCTAssertEqual(document.fieldNames, ["title", "photo", "width"])
        XCTAssertEqual((-1 ... 2).map { document.soleEvent(ofAction: $0) }, [nil, "menu", nil, nil])
    }

    func testAHostAsksHowManyExpressionsAndActionsAPageHas() throws {
        let document = try LoomCompiler.compile(#"state n = 1 VStack { Text("\(n + 1)").onTap { n += 2 } Text("\(n * 3)") }"#)
        let decoded = try Document(data: document.encoded())
        XCTAssertEqual([document, decoded, LoomPlans.notice].map(\.expressionCount), [document.exprs.count, document.exprs.count, 1])
        XCTAssertEqual([document.actionCount, decoded.actionCount], [1, 1])
    }
}

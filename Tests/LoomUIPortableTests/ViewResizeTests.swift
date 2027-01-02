import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class ViewResizeTests: XCTestCase {
    private func page(_ source: String) throws -> LoomLayoutSession {
        LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
    }

    func testANewSizeForcesTheUpdateUnlessADrawnViewKeepsItsLayout() {
        for (keepsLayout, committed, forces) in [(false, true, true), (false, false, true), (true, false, true), (true, true, false)] {
            XCTAssertEqual(LoomSizeChange(keepsLayout: keepsLayout, committed: committed, passes: 0).forcesUpdate, forces, "\(keepsLayout) \(committed)")
        }
    }

    func testASizeThatTheHostAlreadyDrewIsNotDrawnAgain() {
        let change = LoomSizeChange(keepsLayout: false, committed: true, passes: 7)
        XCTAssertFalse(change.needsUpdate(hasHost: true, passes: 8))
        XCTAssertTrue(change.needsUpdate(hasHost: true, passes: 7))
        XCTAssertTrue(change.needsUpdate(hasHost: false, passes: 7))
        XCTAssertTrue(change.needsUpdate(hasHost: false, passes: 8))
    }

    func testADocumentLearnsTheSizeOfItsViewInWholePoints() throws {
        let states = "state wide = 1\nstate tall = 2\nRect()"
        let size = CGSize(width: 420.75, height: 520.5)
        for (meta, wide, tall) in [
            ("meta widthState = \"wide\"\nmeta heightState = \"tall\"\n", 420, 520), ("meta widthState = \"wide\"\n", 420, 2),
            ("meta heightState = \"tall\"\n", 1, 520), ("meta widthState = \"other\"\nmeta heightState = 3\n", 1, 2), ("", 1, 2),
        ] {
            let runtime = try page(meta + states).runtime
            runtime.publishViewSize(size)
            XCTAssertEqual(runtime.value(of: "wide"), .int(wide), meta)
            XCTAssertEqual(runtime.value(of: "tall"), .int(tall), meta)
        }
    }

    func testAPageFollowsMetadataGivenAfterItWasCompiled() throws {
        let source = "state wide = 1\nText(\"\\(wide)\").onTap { wide = 2 }"
        var changed = try LoomCompiler.compile(source)
        changed.meta = ["widthState": "wide"]
        for document in [try LoomCompiler.compile("meta widthState = \"wide\"\n" + source), changed] {
            let page = LoomLayoutSession(document: document, measurer: ZeroTextMeasurer())
            _ = page.layout(in: CGSize(width: 320, height: 40))
            XCTAssertEqual(page.runtime.value(of: "wide"), .int(320))
        }
    }
}

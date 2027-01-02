import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class HitDepthOrderTests: XCTestCase {
    func testHitOrderTracksDepthChangesAndKeepsSourceOrderForTies() throws {
        _ = NSApplication.shared
        let source = """
        meta hitTestDepthContainer = "stack"
        state front = 3
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 50, height: 50).id("first").zIndex(front).onTap { }
            Rect().frame(width: 50, height: 50).id("second").zIndex(1).onTap { }
            Rect().frame(width: 50, height: 50).id("third").zIndex(1).onTap { }
        }.frame(width: 50, height: 50).id("stack")
        """
        let frame = CGRect(x: 0, y: 0, width: 50, height: 50)
        var view = openPage(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        view.updateNow()
        let point = CGPoint(x: 20, y: 20)
        func hitID() -> String? {
            view.hitID(at: point) { !$0.isEmpty && $0 != "stack" }
        }
        XCTAssertEqual(hitID(), "first")
        XCTAssertEqual(hitID(), "first")
        view.runtime.set("front", .int(1))
        view.updateNow()
        XCTAssertEqual(hitID(), "third")
        view.runtime.set("front", .int(2))
        view.updateNow()
        XCTAssertEqual(hitID(), "first")
        view = openPage(document: view.session.document, initialState: ["front": .int(2)], frame: frame, trust: .untrusted)
        XCTAssertEqual(hitID(), "third")
    }
}

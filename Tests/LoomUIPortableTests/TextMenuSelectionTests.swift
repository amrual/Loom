import Foundation
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class TextMenuSelectionTests: XCTestCase {
    func testTextMenuKindAndViewSwipeRules() throws {
        let doc = try LoomCompiler.compile("""
            state hit = 0
            VStack {
                Text("plain").id("plain")
                Text("sel").selectable().id("sel")
                VStack { Text("linked").selectable().id("linked") }.onLink { hit = 1 }
                Text("hidden").selectable().hidden().id("hidden")
                Spacer().onSwipe { hit = 1 }.disabled(true).id("disabled")
                Spacer().onSwipe { hit = 1 }.id("swipe")
            }
            """)
        let session = LoomLayoutSession(document: doc, measurer: FixedTextMeasurer(text: CGSize(width: 40, height: 12)))
        let root = session.layout(in: CGSize(width: 200, height: 200))
        func element(_ id: String) throws -> Element { try XCTUnwrap(LoomInputLookup.element(id: id, in: root)) }
        XCTAssertNil(LoomTextMenuKind.of(try element("plain")) { false })
        XCTAssertEqual(LoomTextMenuKind.of(try element("sel")) { false }, .linksOrSelection)
        XCTAssertEqual(LoomTextMenuKind.of(try element("linked")) { false }, .linksOrSelection)
        XCTAssertEqual(LoomTextMenuKind.of(try element("linked")) { true }, .anywhere)
        XCTAssertNil(LoomTextMenuKind.of(try element("hidden")) { true })

        let target = try element("swipe")
        XCTAssertFalse(LoomViewSwipe.takes(try element("disabled")))
        XCTAssertTrue(LoomViewSwipe.takes(target))
        for rtl in [false, true] {
            let swipe = LoomLayoutSession(document: try LoomCompiler.compile("""
            state hit = 0
            Rect().frame(width: 100, height: 100).onSwipe { hit = direction }
            """), measurer: ZeroTextMeasurer())
            XCTAssertTrue(swipe.runtime.render([100, 100, 0, 1, 1, .int((1 << 25) | (rtl ? 2 : 0)), .null, 1], []))
            for (phase, dx) in [(1, 0), (4, -60), (8, 0)] {
                let reply = try XCTUnwrap(swipe.runtime.pointer([3, 50, 50, .int(dx), 0, .int(phase), 0, true, 0, false], window: .zero, flags: 0, time: Double(phase)))
                XCTAssertEqual(reply.flags & 4 != 0, phase == 4)
                XCTAssertEqual(swipe.runtime.value(of: "hit")?.asInt, phase == 8 ? (rtl ? -1 : 1) : 0)
            }
        }
    }
}

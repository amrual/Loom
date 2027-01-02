import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class ScrollToTests: XCTestCase {
    func testHorizontalScrollActionsRespectAnimation() throws {
        let view = try make("""
        import scroll
        ScrollView(.horizontal) {
            HList { for i in range(12) key i { Text("Card").frame(width: 90, height: 74).id("card-\\(i)") } }
        }.id("strip")
        on center() { scroll.to("card-4", "center") }
        on offset(animated) { scroll.toOffset("strip", 120, animated) }
        """, width: 300, height: 90)
        let strip = try XCTUnwrap(view.element(id: "strip"))

        view.handle("center")
        view.updateNow()
        XCTAssertEqual(strip.scrollOffset.x, 255)
        let card = try XCTUnwrap(view.attachmentLayers(id: "card-4").first)
        let content = try XCTUnwrap(sequence(first: card) { $0.superlayer }.first { $0.animation(forKey: LoomRevealMotion.key) != nil })
        let first = content.animation(forKey: LoomRevealMotion.key) as? CABasicAnimation
        XCTAssertEqual(first?.fromValue as? CGFloat, 0)
        XCTAssertEqual(first?.toValue as? CGFloat, -255)

        view.handle("offset", [.bool(false)])
        view.updateNow()
        XCTAssertEqual(strip.scrollOffset.x, 120)
        XCTAssertNil(content.animation(forKey: LoomRevealMotion.key))

        view.handle("center")
        view.updateNow()
        view.handle("offset", [.bool(true)])
        view.updateNow()
        XCTAssertEqual(strip.scrollOffset.x, 120)
        let last = content.animation(forKey: LoomRevealMotion.key) as? CABasicAnimation
        XCTAssertEqual(last?.toValue as? CGFloat, -120)
    }
}

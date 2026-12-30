import Foundation
@testable import LoomCore
import XCTest

final class ScrollAccessRuleTests: XCTestCase {
    private func area(_ kind: NodeKind, frame: CGSize = CGSize(width: 300, height: 200), content: CGSize, offset: CGPoint = .zero) -> Element {
        let e = Element(node: 0, kind: kind)
        e.frame = CGRect(origin: .zero, size: frame)
        e.contentSize = content
        e.scrollOffset = offset
        return e
    }

    func testOnlyAnAreaWithRoomToScrollIsOneForAScreenReader() {
        XCTAssertTrue(area(.scroll, content: CGSize(width: 300, height: 900)).isScrollArea)
        XCTAssertTrue(area(.hscroll, content: CGSize(width: 900, height: 200)).isScrollArea)
        XCTAssertFalse(area(.scroll, content: CGSize(width: 300, height: 200)).isScrollArea)
        XCTAssertFalse(area(.hscroll, content: CGSize(width: 300, height: 900)).isScrollArea)
        XCTAssertFalse(area(.vstack, content: CGSize(width: 300, height: 900)).isScrollArea)
    }

    func testAPageCanStartWhereAGlideIsGoing() {
        let list = area(.scroll, content: CGSize(width: 300, height: 1_200), offset: CGPoint(x: 0, y: 100))
        XCTAssertEqual(list.scrollOffset(turning: .down), 276)
        XCTAssertEqual(list.scrollOffset(turning: .down, from: 400), 576)
        XCTAssertEqual(list.scrollOffset(turning: .up, from: 400), 224)
        XCTAssertNil(list.scrollOffset(turning: .right))
    }

    func testOffsetsClampInsideTheArea() {
        let list = area(.scroll, content: CGSize(width: 300, height: 1_200), offset: CGPoint(x: 0, y: 100))
        XCTAssertEqual(list.clampedScrollOffset(1_300), 1_000)
        XCTAssertEqual(list.clampedScrollOffset(-3), 0)
    }
}

import LoomCore
import Foundation
@testable import LoomUI
import XCTest

private final class StubToken {
    let frame: CGRect

    init(x: CGFloat, y: CGFloat = 4, width: CGFloat = 60) { frame = CGRect(x: x, y: y, width: width, height: 22) }

    var clear: CGRect { CGRect(x: frame.width - 21, y: 4, width: 13, height: 13) }
}

final class TokenPointerTests: XCTestCase {
    private let first = StubToken(x: 5), second = StubToken(x: 70)

    private func hit(_ x: CGFloat, _ y: CGFloat = 15, in tokens: [StubToken]? = nil) -> LoomTokenHit<StubToken>? {
        LoomTokenHit(at: CGPoint(x: x, y: y), in: tokens ?? [first, second], frame: \.frame, clear: \.clear)
    }

    func testAHitNamesTheTokenAndItsClearButton() throws {
        XCTAssertTrue(try XCTUnwrap(hit(10)).token === first)
        XCTAssertFalse(try XCTUnwrap(hit(10)).onClear)
        XCTAssertTrue(try XCTUnwrap(hit(50)).onClear)
        XCTAssertTrue(try XCTUnwrap(hit(115)).token === second)
        XCTAssertTrue(try XCTUnwrap(hit(115)).onClear, "the button is measured from its own token")
        XCTAssertNil(hit(67), "the gap between tokens is empty")
        XCTAssertNil(hit(10, 27))
    }

    func testAValueHostHitsOnlyActiveTokensAndUsesAbsoluteClearFrames() throws {
        let frame = CGRect(x: 10, y: 4, width: 60, height: 22), at = CGPoint(x: 20, y: 15)
        func hit(_ active: (Int) -> Bool) -> LoomTokenHit<Int>? {
            LoomTokenHit(at: at, in: [1, 2], frame: { _ in frame }, clear: { CGRect(x: $0 == 1 ? 14 : 49, y: 8, width: 13, height: 13) }, clearIsLocal: false, active: active)
        }
        XCTAssertEqual(hit { _ in true }?.token, 2); XCTAssertFalse(try XCTUnwrap(hit { _ in true }).onClear)
        XCTAssertEqual(hit { $0 == 1 }?.token, 1); XCTAssertTrue(try XCTUnwrap(hit { $0 == 1 }).onClear)
        XCTAssertNil(hit { _ in false })
    }

    func testTheTopmostOfTwoTokensThatCrossWhileTheyMoveIsHit() throws {
        let over = StubToken(x: 30)
        XCTAssertTrue(try XCTUnwrap(hit(40, in: [first, over])).token === over)
        XCTAssertTrue(try XCTUnwrap(hit(20, in: [first, over])).token === first)
    }
}

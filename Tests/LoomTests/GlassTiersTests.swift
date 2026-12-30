import Foundation
import LoomCore
import XCTest

final class GlassTiersTests: XCTestCase {
    private func frame(_ x: CGFloat, _ width: CGFloat = 20) -> CGRect {
        CGRect(x: x, y: 0, width: width, height: 20)
    }

    private func choice(_ frame: CGRect, beside tiers: [[CGRect]], covered: Bool = false, takes: (Int) -> Bool = { _ in true }) -> LoomGlassTierChoice {
        LoomGlassTierChoice.next(blends: false, tiers: tiers.count, limit: LoomGlassTierChoice.limit, hasRoom: {
            LoomGlassTierChoice.hasRoom(for: frame, beside: tiers[$0], spacing: 0) { $0 }
        }, takes: takes, isCovered: { covered })
    }

    func testGlassOnGlassGoesToTheContainerAbove() {
        let card = frame(0, 100), pill = frame(70), far = frame(200), near = frame(220.4)
        XCTAssertEqual(choice(card, beside: []), .make)
        XCTAssertEqual(choice(pill, beside: [[card]]), .make)
        XCTAssertEqual(choice(far, beside: [[card], [pill]]), .join(0))
        XCTAssertEqual(choice(near, beside: [[card, far], [pill]]), .join(1))
        XCTAssertEqual(choice(frame(240.95), beside: [[card, far], [pill, near]]), .join(0))
    }

    func testAGlassGoesAboveTheLastGlassItOverlaps() {
        let a = frame(0), b = frame(15), c = frame(30)
        XCTAssertEqual(choice(b, beside: [[a]]), .make)
        XCTAssertEqual(choice(c, beside: [[a], [b]]), .make)
        XCTAssertEqual(choice(frame(45), beside: [[a], [b], [c]]), .refuse)
        XCTAssertEqual(choice(frame(100), beside: [[a], [b], [c]]), .join(0))
    }

    func testAFourthGlassInAPileStaysAloneAndCoversTheNext() {
        let pane = frame(0, 40), tiers = [[pane], [pane], [pane]]
        XCTAssertEqual(choice(pane, beside: []), .make)
        XCTAssertEqual(choice(pane, beside: [[pane]]), .make)
        XCTAssertEqual(choice(pane, beside: [[pane], [pane]]), .make)
        let fourth = frame(30, 40), next = frame(60, 40)
        XCTAssertEqual(choice(fourth, beside: tiers), .refuse)
        XCTAssertEqual(choice(next, beside: tiers, covered: fourth.intersects(next)), .refuse)
        XCTAssertEqual(choice(frame(80), beside: tiers, covered: fourth.intersects(frame(80))), .join(0))
    }

    func testGlassOverEarlierContentStaysAlone() {
        let content = frame(0, 30), empty = frame(100, 0)
        XCTAssertEqual(choice(frame(20), beside: [], covered: content.intersects(frame(20))), .refuse)
        XCTAssertEqual(choice(frame(95), beside: [], covered: !empty.isEmpty && empty.intersects(frame(95))), .make)
        XCTAssertEqual(choice(frame(95), beside: [[frame(95)]], covered: frame(90, 40).intersects(frame(95))), .refuse)
    }

    func testOnlyGlassThatSharesAPassSharesAContainer() {
        XCTAssertEqual(choice(frame(0), beside: []), .make)
        XCTAssertEqual(choice(frame(50), beside: [[frame(0)]], takes: { _ in false }), .make)
        XCTAssertEqual(choice(frame(100), beside: [[frame(0)], [frame(50)]], takes: { $0 == 0 }), .join(0))
        let full = [[frame(0), frame(50)], [frame(100), frame(150)], [frame(200), frame(250)]]
        for (index, expected) in [LoomGlassTierChoice.make, .join(0), .make, .join(1), .make, .join(2), .refuse].enumerated() {
            let tiers = full.prefix((index + 1) / 2).map { $0.filter { $0.minX < CGFloat(index) * 50 } }
            XCTAssertEqual(choice(frame(CGFloat(index) * 50), beside: tiers, takes: { tiers[$0].count < 2 }), expected)
        }
    }
}

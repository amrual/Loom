import CLoomBridge
import Foundation
import LoomCore
import XCTest

final class MenuControlsTests: XCTestCase {
    func testASliderIsReadWithItsLimitsAndIcons() throws {
        XCTAssertNil(LoomMenuSlider.parse(.record(["min": .double(2), "max": .double(1)])))
        let slider = try XCTUnwrap(LoomMenuSlider.parse(.record([
            "min": .double(0.2), "max": .double(2.5), "mid": .double(1.0), "value": .double(1.0),
            "icon": .string("menu_speed"), "mutedIcon": .string("menu_muted"), "onChange": .string("rateChanged")
        ])))
        XCTAssertTrue(slider.isSpeed)
        XCTAssertEqual(slider.iconOff, "menu_muted")
        XCTAssertEqual(slider.onChange, "rateChanged")
        let volume = try XCTUnwrap(LoomMenuSlider.parse(.record(["value": .double(0.8)])))
        XCTAssertFalse(volume.isSpeed)
        XCTAssertEqual([slider.middle, volume.middle], [1, 0.5])
    }

    func testTheTilesOfAStripAreRead() {
        let tiles = LoomMenuTile.parseStrip(.list([
            .record(["id": .string("like"), "label": .string("Like"), "media": .string("emoji:like"), "size": .double(26)]),
            .record(["id": .string("star"), "image": .string("img:star")]),
            .record(["id": .string("more"), "icon": .string("menu_expand"), "size": .double(20)]),
            .record(["label": .string("empty")])
        ]))
        XCTAssertEqual(tiles.count, 3)
        XCTAssertEqual(tiles.map(\.kind), [.media, .image, .icon])
    }

    func testAnchorPlacementBubblePoseAndSubtreeHelpers() throws {
        XCTAssertNil(LoomMenuAnchorPlacement.parse(["trailingAnchor": .string("")]))
        XCTAssertEqual(LoomMenuAnchorPlacement.parse(["trailingAnchor": .string("more"), "anchorX": .double(38), "anchorY": .double(30)]),
                       LoomMenuAnchorPlacement(trailingAnchor: "more", anchorX: 38, anchorY: 30))
        let size = CGSize(width: 160, height: 100)
        XCTAssertNil(LoomMenuBubble.pose(opened: nil, closed: nil, at: 1, still: false, restingRadius: 8, size: size))
        XCTAssertNil(LoomMenuBubble.pose(opened: 0, closed: 1, at: 1, still: true, restingRadius: 8, size: size))
        let stillOpen = try XCTUnwrap(LoomMenuBubble.pose(opened: 0, closed: nil, at: 0, still: true, restingRadius: 8, size: size))
        XCTAssertEqual(stillOpen.scale, 1)
        XCTAssertEqual(stillOpen.opacity, 1)
        XCTAssertFalse(stillOpen.isMoving)
        let opening = try XCTUnwrap(LoomMenuBubble.pose(opened: 1, closed: nil, at: 1, still: false, restingRadius: 8, size: size))
        XCTAssertEqual(opening.scale, Double(LoomMenuBubble.appearScale), accuracy: 1e-6)
        XCTAssertTrue(opening.isMoving)
    }

    func testTheRowsOfADocumentReachTheGrowthOfTheMenu() {
        func grown(_ rows: [Value]) -> (LoomMenuGrown, [LoomMenuFrame]) {
            let motion = LoomMenuMotion(show: -1, hide: 0.15, reveal: ["frames": .list(rows), "band": 0.25])
            XCTAssertEqual([motion.show, motion.hide], [0, 0.15])
            var growth = LoomMenuGrowth(from: .zero, in: CGRect(x: 0, y: 0, width: 200, height: 100), flipped: false)
            growth.seconds = 0.25
            return growth.frames(motion.reveal)
        }
        let (own, frames) = grown([[0.25, 0.5, 0.75, 0.125], [1, 1, 1, 1]])
        XCTAssertEqual([own.count, frames.count], [2, 2])
        XCTAssertTrue(own.unfolds)
        XCTAssertEqual(own.band, 0.25)
        XCTAssertEqual(frames[0].rect.tokenRect, CGRect(x: 0, y: 50, width: 50, height: 50))
        XCTAssertEqual([frames[0].opacity, frames[0].fadeStart, frames[0].fadeEnd], [0.75, 0.875, 0.625])
        for row in [[0, 0, 0], [1, 1.1, 1, 1], [1, 1, .double(.nan), 1]] as [Value] {
            let (built, frames) = grown([[1, 1, 1, 1], row, [1, 1, 1, 1]])
            XCTAssertEqual([built.count, frames.count], [31, 31])
            XCTAssertEqual(built.band, 0)
        }
    }

    func testMotionsAreEqualWhenTheSamePlanComesOutOfTheirDocuments() {
        func motion(_ rows: [Value], band: Value = 0.25, more: [String: Value] = [:], show: Double = 0.25) -> LoomMenuMotion {
            LoomMenuMotion(show: show, hide: nil, reveal: .record(LoomRecord(["frames": .list(rows), "band": band].merging(more) { $1 })))
        }
        let none = LoomMenuMotion(show: 0.25, hide: nil), rows: [Value] = [[0.25, 0.5, 0.75, 0.125], [1, 1, 1, 1]]
        for empty in [[[1, 1, 1, 1]], [], [[0, 0, 0], [1, 1, 1, 1]], [[1, 1.1, 1, 1], [1, 1, 1, 1]], [[1, 1, 1, 1], [0.5, 1, 1, 1]]] as [[Value]] {
            XCTAssertEqual(motion(empty), none)
        }
        XCTAssertEqual(motion(rows, band: 1.5), none)
        XCTAssertEqual(LoomMenuMotion(show: 0.25, hide: nil, reveal: .string("none")), none)
        XCTAssertEqual(motion(rows, more: ["note": .string("ignored")]), motion(rows))
        XCTAssertEqual(motion([[0.25, 0.5, 0.75, 0.125], [.double(1), .double(1), .double(1), .double(1)]]), motion(rows))
        XCTAssertNotEqual(motion(rows), none)
        XCTAssertNotEqual(motion([[1, 1, 1, 1], [1, 1, 1, 1]], band: 0), none)
        for index in 0 ..< 4 {
            var row: [Value] = [0.25, 0.5, 0.75, 0.125]
            row[index] = 0.375
            XCTAssertNotEqual(motion([.list(row), rows[1]]), motion(rows))
        }
        XCTAssertNotEqual(motion(rows, band: 0.5), motion(rows))
        XCTAssertNotEqual(motion(rows, show: 0.5), motion(rows))
        XCTAssertNotEqual(LoomMenuMotion(show: 0.25, hide: 0.1), none)
    }
}

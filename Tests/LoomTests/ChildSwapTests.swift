import CLoomBridge
import LoomCompiler
@testable import LoomCore
import XCTest

final class ChildSwapTests: XCTestCase {
    func testAContainerPushesFromTheSideOfTheReadingDirection() {
        func move(_ name: String, rightToLeft: Bool = false) -> LoomSwapMove { LoomContentTransition.container(name, animation: 0, rightToLeft: rightToLeft).move }
        XCTAssertEqual([move("pushFromLeft"), move("pushFromLeft", rightToLeft: true)], [.push(from: .left), .push(from: .right)])
        XCTAssertEqual([move("pushFromRight"), move("pushFromRight", rightToLeft: true)], [.push(from: .right), .push(from: .left)])
        XCTAssertEqual([move("moveInFromTop"), move("moveInFromTop", rightToLeft: true)], [.moveIn(from: .bottom), .moveIn(from: .bottom)])
        XCTAssertEqual([move("fade"), move("flipOrFade", rightToLeft: true)], [.fade, .fade])
    }

    func testAContainerSwapsInTheTimeOfItsView() {
        func transition(_ name: String, _ animation: Double) -> LoomContentTransition { .container(name, animation: animation, rightToLeft: false) }
        XCTAssertEqual([transition("fade", 0).duration, transition("fade", 0.4).duration, transition("flipOrFade", 0.4).duration], [0.18, 0.4, 0.2])
        XCTAssertEqual([transition("fade", 0).easesOut, transition("fadeWithDefaultTiming", 0).easesOut], [true, false])
    }

    func testAPushMovesBothPicturesAndAPageMovesInOverTheOldOne() {
        typealias Pose = LoomSwapMove.Pose
        let size = CGSize(width: 40, height: 20.5), sides: [(edge: LoomSwapMove.Edge, x: Double, y: Double, way: Double)] = [(.left, -1, 0, 40), (.right, 1, 0, 40), (.top, 0, -1, 20.5), (.bottom, 0, 1, 20.5)]
        for (edge, x, y, way) in sides {
            for (progress, old, new) in [(0, 1, 0), (0.25, 1, 0.5), (0.5, 1, 1), (0.75, 0.5, 1), (1, 0, 1)] as [(Double, Double, Double)] {
                let push = LoomSwapMove.push(from: edge).poses(at: progress, across: size), over = LoomSwapMove.moveIn(from: edge).poses(at: progress, across: size)
                let gone = (way * progress).rounded(), left = way - gone
                XCTAssertEqual(push.old, Pose(x: -gone * x, y: -gone * y, opacity: old), "\(edge) \(progress)")
                XCTAssertEqual(push.new, Pose(x: left * x, y: left * y, opacity: new), "\(edge) \(progress)")
                XCTAssertEqual(over.old, Pose(x: 0, y: 0, opacity: old), "\(edge) \(progress)")
                XCTAssertEqual(over.new, push.new, "\(edge) \(progress)")
            }
        }
        for progress in [0, 0.25, 1] {
            let fade = LoomSwapMove.fade.poses(at: progress, across: size)
            XCTAssertEqual([fade.old, fade.new], [Pose(x: 0, y: 0, opacity: 1 - progress), Pose(x: 0, y: 0, opacity: progress)])
        }
    }

    func testOnlyContainersThatNameATransitionAreFollowed() throws {
        let followed = "ZStack { Rect() }.contentTransition(\"fade\")", others = ["Text(\"a\").contentTransition(\"fade\")", "ScrollView { Rect() }.contentTransition(\"fade\")"]
        func count(_ views: [String]) throws -> Int { try LoomCompiler.compile("VStack { \(views.joined(separator: " ")) }").nodes(flagged: LOOM_NODE_SWAPS_CONTENT).count }
        XCTAssertEqual(try count([followed]), 1)
        XCTAssertEqual(try count([followed] + others), 1)
        for other in others { XCTAssertEqual(try count([other]), 0, other) }
    }
}

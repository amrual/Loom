import Foundation
import LoomCore
import LoomGeometry
import XCTest
@testable import LoomUI

final class GlassMemberPlacementTests: XCTestCase {
    private final class Layer: LoomGlassMemberLayer {
        private(set) weak var superlayer: Layer?
        var bounds: CGRect
        var origin: CGPoint
        var press: CGFloat = 1
        private(set) var conversions = 0

        init(_ frame: CGRect, in parent: Layer? = nil) {
            origin = frame.origin
            bounds = CGRect(origin: .zero, size: frame.size)
            superlayer = parent
        }

        var unpressedShift: CGPoint? {
            press == 1 ? nil : CGPoint(x: origin.x - bounds.minX, y: origin.y - bounds.minY)
        }

        private var scaleInWindow: CGFloat { press * (superlayer?.scaleInWindow ?? 1) }

        private func inWindow(_ point: CGPoint) -> CGPoint {
            let x = origin.x + bounds.width / 2 + (point.x - bounds.midX) * press
            let y = origin.y + bounds.height / 2 + (point.y - bounds.midY) * press
            return superlayer?.inWindow(CGPoint(x: x, y: y)) ?? CGPoint(x: x, y: y)
        }

        func convert(_ rect: CGRect, to layer: Layer?) -> CGRect {
            conversions += 1
            let zero = layer?.inWindow(.zero) ?? .zero, outer = layer?.scaleInWindow ?? 1
            let corner = inWindow(rect.origin), scale = scaleInWindow / outer
            return CGRect(x: (corner.x - zero.x) / outer, y: (corner.y - zero.y) / outer, width: rect.width * scale, height: rect.height * scale)
        }
    }

    private let window = Layer(CGRect(x: 0, y: 0, width: 800, height: 600))
    private lazy var group = Layer(CGRect(x: 100, y: 40, width: 400, height: 200), in: window)
    private lazy var row = Layer(CGRect(x: 16, y: 8, width: 256, height: 64), in: group)
    private lazy var box = Layer(CGRect(x: 32, y: 4, width: 128, height: 32), in: row)
    private lazy var member = Layer(CGRect(x: 2, y: 6, width: 64, height: 16), in: box)
    private let resting = CGRect(x: 50, y: 18, width: 64, height: 16)

    private func restingFrame() -> CGRect { LoomGlassMemberPress.restingFrame(of: member, in: group) }

    func testMemberIsPlacedInItsGroup() {
        XCTAssertEqual(restingFrame(), resting)
        XCTAssertEqual(LoomGlassMemberPress.restingFrame(of: row, in: group), CGRect(x: 16, y: 8, width: 256, height: 64))
    }

    func testPressDoesNotMoveTheRestingFrame() {
        for pressed in [[member], [box], [row], [member, box], [member, row], [member, box, row]] {
            pressed.forEach { $0.press = 0.5 }
            XCTAssertNotEqual(member.convert(member.bounds, to: group), resting)
            XCTAssertEqual(restingFrame(), resting, "\(pressed.count) pressed")
            pressed.forEach { $0.press = 1 }
        }
    }

    func testPressOfTheGroupItselfIsNotCounted() {
        group.press = 0.5
        window.press = 2
        XCTAssertEqual(restingFrame(), resting)
        XCTAssertEqual(LoomGlassMemberPress.restingFrame(of: group, in: group), group.bounds)
    }

    func testScrolledLayersShiftTheMember() {
        row.bounds.origin = CGPoint(x: 0, y: 24)
        member.bounds.origin = CGPoint(x: 8, y: 0)
        let scrolled = resting.offsetBy(dx: 0, dy: -24)
        XCTAssertEqual(restingFrame(), scrolled)
        row.press = 0.5
        XCTAssertEqual(restingFrame(), scrolled)
        member.press = 0.5
        XCTAssertEqual(restingFrame(), scrolled)
    }

    func testFrameIsConvertedOnlyWhereItHasToBe() {
        _ = restingFrame()
        XCTAssertEqual(member.conversions, 1)
        row.press = 0.5
        _ = restingFrame()
        XCTAssertEqual([member, box, row, group].map(\.conversions), [2, 0, 0, 0])
        member.press = 0.5
        box.press = 0.5
        _ = restingFrame()
        XCTAssertEqual([member, box, row, group].map(\.conversions), [2, 0, 0, 0])
    }

    func testMemberOutsideTheGroupIsConvertedFromTheLastPressedParent() {
        let other = Layer(CGRect(x: 500, y: 300, width: 100, height: 100), in: window)
        let stray = Layer(CGRect(x: 10, y: 20, width: 30, height: 40), in: other)
        let expected = CGRect(x: 410, y: 280, width: 30, height: 40)
        XCTAssertEqual(LoomGlassMemberPress.restingFrame(of: stray, in: group), expected)
        stray.press = 0.5
        XCTAssertEqual(LoomGlassMemberPress.restingFrame(of: stray, in: group), expected)
        window.press = 0.5
        XCTAssertEqual(LoomGlassMemberPress.restingFrame(of: stray, in: group), expected)
    }

    private let old = CGRect(x: 1, y: 2, width: 30, height: 40)
    private let next = CGRect(x: 9, y: 9, width: 30, height: 40)

    private func move(to frame: CGRect, placed: CGRect, refreshes: Bool = false) -> LoomGlassMemberMove {
        LoomGlassMemberMove.next(to: frame, placed: placed, refreshes: refreshes)
    }

    func testPlacedMemberStaysWhereItIs() {
        XCTAssertEqual(move(to: old, placed: old), .keep)
    }

    func testChangedGlassIsDrawnAgainWhereItIsShown() {
        XCTAssertEqual(move(to: old, placed: old, refreshes: true), .refresh(at: old))
    }

    func testMovedMemberMoves() {
        for refreshes in [false, true] {
            XCTAssertEqual(move(to: next, placed: old, refreshes: refreshes), .move)
        }
        XCTAssertEqual(move(to: next, placed: .null), .move)
    }

    private func press(_ x: CGFloat, _ y: CGFloat) -> LoomTransform3D {
        var press = LoomTransform3D.identity
        press.m11 = x
        press.m22 = y
        return press
    }

    func testPressMovesTheMemberTowardsTheAnchor() {
        let placed = CGRect(x: 0, y: 20, width: 20, height: 40)
        var pull = press(0.5, 0.75)
        pull.m41 = 3
        pull.m42 = -1
        let target = LoomGlassMemberPress.target(pull, of: placed, around: CGPoint(x: 50, y: 100))
        XCTAssertEqual(target.m41, 23)
        XCTAssertEqual(target.m42, 14)
        XCTAssertEqual([target.m11, target.m22, target.m33, target.m44], [0.5, 0.75, 1, 1])
        let frame = CGRect(x: 110, y: 40, width: 30, height: 60)
        XCTAssertEqual(LoomGlassMemberPress.offset(of: frame, around: CGPoint(x: 100, y: 50), scaleX: 1.5, scaleY: 1.5), CGPoint(x: 12.5, y: 10))
        XCTAssertEqual(LoomGlassMemberPress.offset(of: frame, around: CGPoint(x: 100, y: 50), scaleX: 2, scaleY: 1), CGPoint(x: 25, y: 0))
    }

    func testPressedMemberStaysOnItsLayer() {
        row.press = 0.5
        let anchor = CGPoint(x: row.origin.x + row.bounds.width / 2, y: row.origin.y + row.bounds.height / 2)
        let target = LoomGlassMemberPress.target(press(0.5, 0.5), of: restingFrame(), around: anchor)
        let layer = member.convert(member.bounds, to: group)
        XCTAssertEqual(resting.midX + target.m41, layer.midX)
        XCTAssertEqual(resting.midY + target.m42, layer.midY)
        XCTAssertEqual(resting.width * target.m11, layer.width)
    }
}

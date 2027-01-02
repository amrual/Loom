import CLoomBridge
import Foundation
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class RowMotionLayersTests: XCTestCase {
    private final class Layer {
        var top: CGFloat?
        weak var parent: Layer?
        var children: [Layer] = []

        init(_ top: CGFloat? = 0, _ children: [Layer] = []) {
            self.top = top
            self.children = children
            for child in children { child.parent = self }
        }
    }

    private let motion = LoomRowInnerMotion<Layer>(children: { $0.children }, top: { $0.top })

    private func capture(_ frame: CGRect, drawn: [ObjectIdentifier: CGRect] = [:]) -> LoomRowCapture {
        LoomRowCapture(frame: frame, wasClipping: false, drawnFrames: drawn, nativeFrames: [:], inner: [:])
    }

    func testAnAnchorHoldsByItsRowOrByItsFirstKnownLayer() throws {
        let old = CGRect(x: 0, y: 50, width: 10, height: 10), target = CGRect(x: 0, y: 80, width: 10, height: 10)
        let fresh = Layer(0), detached = Layer(nil), known = Layer(95)
        let row = capture(old, drawn: [ObjectIdentifier(detached): old, ObjectIdentifier(known): CGRect(x: 0, y: 55, width: 5, height: 5)])
        let settled: (Layer) -> CGRect? = { $0.top.map { CGRect(x: 0, y: $0, width: 5, height: 5) } }
        XCTAssertEqual(row.heldShift(to: target, drawnBy: nil, settled: settled), -30)
        XCTAssertEqual(row.heldShift(to: target, drawnBy: [fresh, detached, known], settled: settled), -40)
        XCTAssertNil(row.heldShift(to: target, drawnBy: [fresh, detached], settled: settled))
        var parts = [known, fresh].map { layer in
            var part = LoomRowPart()
            part.before = LoomControlRect(row.drawnFrames[ObjectIdentifier(layer)])
            part.after = LoomControlRect(settled(known))
            return part
        }
        let policy = LoomRowMotionPolicy(document: try LoomCompiler.compile("state entryDirectives = map(range(128), i => 1)\nSpacer()"))
        _ = policy.step(of: 7, in: LoomRowMotionPlan(), captured: row, target: target, hosted: false, down: 1, parts: &parts)
        XCTAssertEqual(parts.map(\.innerStart), [55, 65])
    }

    func testInnerLayersStayWhereTheyWereOnScreen() {
        let deep = Layer(140), moved = Layer(130, [deep]), close = Layer(110.4), new = Layer(150, [Layer(155)]), lost = Layer(nil, [Layer(1)])
        let root = Layer(100, [moved, close, new, lost])
        var tops: [ObjectIdentifier: CGFloat] = [:]
        tops[ObjectIdentifier(moved)] = 20
        tops[ObjectIdentifier(deep)] = 45
        tops[ObjectIdentifier(close)] = 10
        var settled: [(Layer, Layer, CGFloat)] = []
        motion.hold(root, start: 0, end: 100, captured: tops, movesItself: { _ in false }) { settled.append(($0, $1, $2)) }
        XCTAssertEqual(settled.map(\.2), [-10, 15, 0])
        XCTAssertTrue(settled[0].0 === moved && settled[0].1 === root)
        XCTAssertTrue(settled[1].0 === deep && settled[1].1 === moved)
        XCTAssertTrue(settled[2].0 === close)
        settled = []
        motion.hold(root, start: 0, end: 100, captured: tops, movesItself: { $0 === moved }) { settled.append(($0, $1, $2)) }
        XCTAssertEqual(settled.map(\.2), [15, 0])
        XCTAssertTrue(settled[0].0 === deep && settled[1].0 === close)
    }

    func testCaptureStopsAtItsDepthAndItsCount() {
        var chain = Layer(99)
        for top in (0 ..< 20).reversed() { chain = Layer(CGFloat(top), [chain]) }
        var tops: [ObjectIdentifier: CGFloat] = [:]
        motion.capture(chain, into: &tops)
        XCTAssertEqual(tops.values.sorted(), (1 ... 12).map { CGFloat($0) })
        tops = [:]
        motion.capture(Layer(0, [Layer(nil)] + (0 ..< 200).map { Layer(CGFloat($0)) }), into: &tops)
        XCTAssertEqual(tops.count, 160)
    }

    func testOnlyPositionTransformAndBoundsMoveALayer() {
        for path in ["position", "position.y", "transform.scale", "bounds", "bounds.size.height"] { XCTAssertTrue(LoomRowLayers.movesLayer(path), path) }
        for path in ["opacity", "boundsKey", "contents", ""] { XCTAssertFalse(LoomRowLayers.movesLayer(path), path) }
    }

    func testARowCollectsItsTopmostLayersAndTheHostedOnesOutsideThem() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        VStack {
            VStack { Rect().id("inside") Rect().id("lifted") }.id("card")
            Rect().id("hidden")
            Rect().id("loose")
            Media("a").id("own")
            Media("b").id("covered")
            Media("c").id("again")
        }
        """), trust: .app)
        let root = try XCTUnwrap(runtime.root)
        var elements: [String: Element] = [:]
        root.forEachDescendant { elements[$0.style.id] = $0 }
        let inside = Layer(), card = Layer(0, [inside]), lifted = Layer(), hidden = Layer(), loose = Layer(), own = Layer(), covered = Layer()
        let stage = Layer(0, [card, lifted, hidden, own])
        card.children.append(covered)
        covered.parent = card
        for (id, layer) in ["inside": inside, "card": card, "lifted": lifted, "hidden": hidden, "loose": loose] {
            let element = try XCTUnwrap(elements[id])
            element.renderObject = layer
            element.rendered = id != "hidden"
        }
        let drawn = LoomRowLayers.drawn(in: root, parent: \Layer.parent)
        XCTAssertEqual(drawn.map(ObjectIdentifier.init), [card, lifted].map(ObjectIdentifier.init))
        let hosts = ["own": own, "covered": covered, "again": own]
        let hosted = LoomRowLayers.hosted(in: root, outside: drawn, parent: \Layer.parent) { hosts[$0.style.id] }
        XCTAssertEqual(hosted.map(ObjectIdentifier.init), [ObjectIdentifier(own)])
        XCTAssertTrue(own.parent === stage)
    }
}

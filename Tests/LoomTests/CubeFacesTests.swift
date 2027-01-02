import Foundation
import LoomCompiler
import LoomCore
import LoomGeometry
import XCTest

final class CubeFacesTests: XCTestCase {
    private let frame = CGRect(x: 30, y: 10, width: 200, height: 80)

    private func cube(_ fields: [String: Value]) throws -> LoomCubeState { try XCTUnwrap(LoomCubeState(.record(LoomRecord(fields)))) }

    private func place(_ p: CGPoint, _ t: LoomTransform3D) -> CGPoint {
        let w = t.m14 * p.x + t.m24 * p.y + t.m44
        return CGPoint(x: (t.m11 * p.x + t.m21 * p.y + t.m41) / w, y: (t.m12 * p.x + t.m22 * p.y + t.m42) / w)
    }

    private func assertEqual(_ a: CGPoint, _ b: CGPoint, _ message: String, line: UInt = #line) {
        XCTAssertEqual(a.x, b.x, accuracy: 1e-6, message, line: line)
        XCTAssertEqual(a.y, b.y, accuracy: 1e-6, message, line: line)
    }

    func testTheShownFaceLiesFlatAtBothEnds() throws {
        for direction in ["left", "right"] {
            let state = try cube(["direction": .string(direction)])
            for face in 0...1 {
                let t = LoomCubeGeometry.transform(state: state, face: face, at: CGFloat(face), in: frame)
                for p in [frame.origin, CGPoint(x: frame.maxX, y: frame.maxY)] { assertEqual(place(p, t), p, "\(direction) \(face)") }
            }
        }
    }

    func testTheFacesShareAnEdgeAllTheWay() throws {
        for (direction, first, second) in [("right", frame.minX, frame.maxX), ("left", frame.maxX, frame.minX)] {
            let state = try cube(["direction": .string(direction)])
            for progress in [0.1, 0.5, 0.9] {
                let turns = (0...1).map { LoomCubeGeometry.transform(state: state, face: $0, at: CGFloat(progress), in: frame) }
                for y in [frame.minY, frame.maxY] {
                    assertEqual(place(CGPoint(x: first, y: y), turns[0]), place(CGPoint(x: second, y: y), turns[1]), "\(direction) \(progress)")
                }
            }
        }
    }

    func testLargerFacesTurnAboutTheBox() throws {
        let state = try cube(["direction": .string("right")]), box = CGRect(x: 80, y: 30, width: 100, height: 40)
        for face in 0...1 {
            let small = LoomCubeGeometry.transform(state: state, face: face, at: 0.4, in: box)
            XCTAssertEqual(LoomCubeGeometry.transform(state: state, face: face, at: 0.4, around: box, in: box), small)
            XCTAssertNotEqual(LoomCubeGeometry.transform(state: state, face: face, at: 0.4, around: frame, in: frame), small)
        }
    }

    func testContainerAndFacesHandleDirectLoopGroupAndConditionalWrappers() throws {
        let source = """
        state on = true
        state show = true
        VStack {
            ZStack {
                for name in ["a", "b", "c"] key name {
                    Rect().id(name)
                }
            }.cube(on ? ["progress": 0.4, "direction": "left"] : nil).id("loopCube")
            ZStack {
                Group {
                    Rect().id("g0")
                }
                if show {
                    VStack {
                        Rect().id("nested")
                    }.id("g1")
                }
            }.cube(["progress": 0.5, "direction": "right"]).id("wrappedCube")
        }
        """
        let runtime = LoomRustSession(document: try LoomCompiler.compile(source))
        let loopCube = try XCTUnwrap(LoomInputLookup.element(id: "loopCube", in: runtime.root))
        let a = try XCTUnwrap(LoomInputLookup.element(id: "a", in: runtime.root))
        let b = try XCTUnwrap(LoomInputLookup.element(id: "b", in: runtime.root))
        let c = try XCTUnwrap(LoomInputLookup.element(id: "c", in: runtime.root))
        XCTAssertTrue(LoomCubeGeometry.container(of: a) === loopCube)
        XCTAssertTrue(LoomCubeGeometry.container(of: b) === loopCube)
        XCTAssertEqual(LoomCubeGeometry.faces(of: loopCube).map(ObjectIdentifier.init), [ObjectIdentifier(a), ObjectIdentifier(b)])
        XCTAssertEqual(LoomCubeGeometry.face(of: a)?.index, 0)
        XCTAssertEqual(LoomCubeGeometry.face(of: b)?.index, 1)
        XCTAssertNil(LoomCubeGeometry.face(of: c))
        XCTAssertEqual(LoomCubeGeometry.faceState(of: a)?.state.direction, -1)
        let forEach = try XCTUnwrap(loopCube.children.first)
        XCTAssertNil(LoomCubeGeometry.container(of: forEach))
        XCTAssertNil(LoomCubeGeometry.face(of: forEach))

        let wrappedCube = try XCTUnwrap(LoomInputLookup.element(id: "wrappedCube", in: runtime.root))
        let g0 = try XCTUnwrap(LoomInputLookup.element(id: "g0", in: runtime.root))
        let g1 = try XCTUnwrap(LoomInputLookup.element(id: "g1", in: runtime.root))
        let nested = try XCTUnwrap(LoomInputLookup.element(id: "nested", in: runtime.root))
        XCTAssertEqual(LoomCubeGeometry.faces(of: wrappedCube).map(ObjectIdentifier.init), [ObjectIdentifier(g0), ObjectIdentifier(g1)])
        XCTAssertEqual(LoomCubeGeometry.face(of: g0)?.index, 0)
        XCTAssertEqual(LoomCubeGeometry.face(of: g1)?.index, 1)
        XCTAssertNil(LoomCubeGeometry.container(of: nested))
        XCTAssertNil(LoomCubeGeometry.face(of: nested))

        runtime.set("on", .bool(false))
        runtime.flush()
        XCTAssertNil(LoomCubeGeometry.container(of: a))
        XCTAssertNil(LoomCubeGeometry.face(of: a))
        XCTAssertNil(LoomCubeGeometry.faceState(of: a))
        XCTAssertEqual(LoomCubeGeometry.faces(of: loopCube).map(ObjectIdentifier.init), [ObjectIdentifier(a), ObjectIdentifier(b)])
    }

    func testFaceTransformIdentityForFrontAndRotatedForBack() {
        XCTAssertEqual(LoomCubeGeometry.faceTransform(index: 0, width: 200, direction: 1), .identity)
        XCTAssertEqual(LoomCubeGeometry.faceTransform(index: 0, width: 200, direction: -1), .identity)

        let right = LoomCubeGeometry.faceTransform(index: 1, width: 200, direction: 1)
        XCTAssertEqual(right.m11, 0, accuracy: 1e-6)
        XCTAssertEqual(right.m33, 0, accuracy: 1e-6)
        XCTAssertEqual(right.m13, 1, accuracy: 1e-6)

        let left = LoomCubeGeometry.faceTransform(index: 1, width: 200, direction: -1)
        XCTAssertEqual(left.m11, 0, accuracy: 1e-6)
        XCTAssertEqual(left.m33, 0, accuracy: 1e-6)
        XCTAssertEqual(left.m13, -1, accuracy: 1e-6)
    }

    func testSublayerTransformStartsAtPerspectiveAndMovesWithProgress() {
        let start = LoomCubeGeometry.sublayerTransform(progress: 0, direction: 1, half: 100)
        XCTAssertEqual(start, LoomCubeGeometry.perspective)

        let halfTurn = LoomCubeGeometry.sublayerTransform(progress: 1, direction: 1, half: 100)
        XCTAssertEqual(halfTurn.m14, -LoomCubeGeometry.perspective.m34, accuracy: 1e-9)
        XCTAssertEqual(halfTurn.m34, 0, accuracy: 1e-9)
        XCTAssertEqual(halfTurn.m41, 100, accuracy: 1e-6)
        XCTAssertEqual(halfTurn.m43, -100, accuracy: 1e-6)
        XCTAssertEqual(halfTurn.m44, 1 + 100.0 / 3500.0, accuracy: 1e-9)
    }

    func testPivotedNoOpAtZeroAndShiftsTranslationAroundPivot() {
        let base = LoomTransform3D.identity.scaledBy(x: 2, y: 2, z: 1)
        XCTAssertEqual(LoomCubeGeometry.pivoted(base, dx: 0, dy: 0), base)

        let pivoted = LoomCubeGeometry.pivoted(base, dx: 10, dy: -5)
        XCTAssertEqual(pivoted.m41, -10, accuracy: 1e-6)
        XCTAssertEqual(pivoted.m42, 5, accuracy: 1e-6)
    }

    func testFaceTransformMatchesState() throws {
        let state = try XCTUnwrap(LoomCubeState(.record([
            "progress": .double(0.5),
            "direction": .string("left"),
            "box": .list([.double(10), .double(20), .double(100), .double(60)]),
        ])))
        let combined = LoomCubeGeometry.transform(state: state, face: 0, at: 0, in: CGRect(x: 10, y: 20, width: 100, height: 60))
        XCTAssertEqual(combined.m34, LoomCubeGeometry.perspective.m34, accuracy: 1e-9)
    }
}

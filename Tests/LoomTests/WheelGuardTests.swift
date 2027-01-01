import Foundation
import LoomCompiler
import LoomCore
import XCTest

final class WheelGuardTests: XCTestCase {
    private func views(_ source: String) throws -> (session: LoomLayoutSession, root: Element, inner: Element) {
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroMeasurer())
        let root = session.layout(in: CGSize(width: 100, height: 100))
        var inner: Element?
        root.forEachDescendant { if $0.style.id == "inner" { inner = $0 } }
        return (session, root, try XCTUnwrap(inner))
    }

    func testAFlagHoldsForEverythingInsideItsView() throws {
        for (flag, holds) in [(".blocksPaging()", true), (".blocksPaging(false)", false), ("", false)] {
            let (session, _, inner) = try views("ZStack { ZStack { Rect().id(\"inner\") }\(flag) }")
            withExtendedLifetime(session) { XCTAssertEqual(LoomWheelGuard.holdsPages(under: inner), holds, flag) }
        }
        XCTAssertFalse(LoomWheelGuard.holdsPages(under: nil))
    }

    func testAGuardLooksOnlyUpwards() throws {
        let (session, root, inner) = try views("ZStack { Rect().id(\"inner\").blocksPaging() }")
        withExtendedLifetime(session) {
            XCTAssertTrue(LoomWheelGuard.guards(inner) { $0.style.blocksPaging })
            XCTAssertFalse(LoomWheelGuard.guards(root) { $0.style.blocksPaging })
        }
    }

    func testPagesAndStripsSlideOnOneSpringForTheirOwnTime() {
        let curve = LoomSlideMotion.curve(over: 0.4)
        XCTAssertEqual(curve.progress(at: 0), 0, accuracy: 1e-6)
        XCTAssertEqual(curve.progress(at: 0.4), 1, accuracy: 1e-3)
        XCTAssertEqual(curve.progress(at: 0.2), LoomSlideMotion.curve(over: 0.8).progress(at: 0.4), accuracy: 1e-6)
    }
}

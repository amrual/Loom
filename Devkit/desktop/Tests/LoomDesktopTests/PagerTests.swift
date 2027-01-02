@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class PagerTests: ScreenTestCase {
    func testAReopenedSessionDoesNotUseThePreviousPagesFrames() throws {
        let size = CGSize(width: 200, height: 140)
        let screen = try open("state selected = 1\nPager(selection: $selected) { Rect(); Rect() }", size: size)
        screen.frame(size, scale: 1, time: 0)
        let old = try XCTUnwrap(screen.hostedPage)
        let handle = try XCTUnwrap(old.handle)
        screen.runtime.trust = screen.runtime.trust == .app ? .user : .app
        XCTAssertNil(old.handle)
        screen.frame(size, scale: 1, time: 1)
        XCTAssertTrue(screen.drawsRustPage)
        XCTAssertNotEqual(try XCTUnwrap(screen.hostedPage?.handle), handle)
        XCTAssertEqual(screen.runtime.root.selectedPage, 1)
    }

    func testPagerOwnershipSurvivesInputAheadOfTheNextDisplayTimestamp() throws {
        let size = CGSize(width: 200, height: 200)
        let screen = try Screen(document: LoomCompiler.compile("""
        state page = 0
        ZStack {
            Pager(selection: $page) { Rect(); Rect().frame(width: 200, height: 200).blocksPaging() }.frame(width: 200, height: 200)
        }
        """), title: "", size: size, state: [:])
        var uptime = 7.0
        screen.clock.uptime = { uptime }
        screen.frame(size, scale: 1, time: 0)
        for step in 1...6 {
            if step == 3 { uptime += 0.045 }
            screen.scroll(CGPoint(x: 180, y: 100), dx: -20, dy: 0, precise: true)
            screen.frame(size, scale: 1, time: Double(step) / 60)
        }
        screen.frame(size, scale: 1, time: 5)
        XCTAssertEqual(screen.runtime.value(of: "page"), .int(1))
        screen.scroll(CGPoint(x: 100, y: 100), dx: 120, dy: 0, precise: true)
        screen.frame(size, scale: 1, time: 10)
        XCTAssertEqual(screen.runtime.value(of: "page"), .int(1))
    }

    private func open(_ source: String, _ state: [String: Value] = [:], rightToLeft: Bool = false) throws -> Screen {
        let screen = try make(source, state, rightToLeft: rightToLeft)
        time = 0
        screen.clock.uptime = { [unowned self] in self.time }
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    func testHostRefusalDoesNotBeginEitherNestedTurn() throws {
        let screen = try open("""
        state inner = 0
        state outer = 1
        Pager(selection: $outer) {
            Rect()
            Pager(selection: $inner) { Rect(); Rect() }.fillWidth().fillHeight().onPage { emit("inner") }.id("inner")
            Rect()
        }.fillWidth().fillHeight().onPage { emit("outer") }.id("outer")
        """)
        let pagers = try ["inner", "outer"].map { try XCTUnwrap(screen.element(withId: $0)) }
        let wheel = { screen.scroll(CGPoint(x: 100, y: 100), dx: -230, dy: 0, precise: true) }
        screen.refusesWheel = { _, _ in true }
        XCTAssertEqual(seen { XCTAssertTrue(wheel()) }, [])
        XCTAssertEqual(pagers.map(\.scrollOffset.x), [0, 200])
        XCTAssertFalse(screen.holdsPagerChain)
        screen.refusesWheel = nil
        XCTAssertEqual(seen { XCTAssertTrue(wheel()) }, ["inner", "outer"])
        XCTAssertEqual(pagers.map(\.scrollOffset.x), [200, 230])
        XCTAssertTrue(screen.lift())
        XCTAssertEqual(["inner", "outer"].map { screen.runtime.value(of: $0) }, [.int(1), .int(2)])
    }
}

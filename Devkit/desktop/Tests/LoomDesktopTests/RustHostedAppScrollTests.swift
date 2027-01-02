#if os(Linux) || os(Windows)
import LoomCompiler
import LoomCore
@testable import LoomDesktop
import LoomNavigation
@testable import LoomRenderer
@testable import LoomUI
import XCTest

final class RustHostedAppScrollTests: HostedScrollTestCase {
    func testTheAppReadsFromThePageWhichListIsHeldAndWhichGlides() throws {
        let heard: [[Bool]] = try readScroll(#"ScrollView { Rect().frame(width: 240, height: 2000) }.id("feed").fillWidth().fillHeight()"#, update: false) { view, screen in
            let feed = try XCTUnwrap(view.scrollElement(id: "feed"))
            func read(_ dy: Double, phase: Int = 0, momentum: Int = 0) -> [Bool] {
                turn(screen, dy, phase: phase, momentum: momentum)
                return [view.isScrollTouched(feed), view.isGliding(feed), view.animatedScrollOffset(of: feed) != nil]
            }
            return [read(-40), read(0, phase: 8), read(-20, momentum: 4)]
        }
        XCTAssertEqual(heard, [[true, false, false], [false, false, false], [false, true, true]])
    }

    func testAPositionTheAppHoldsBeforeTheListIsAdoptedReachesRust() throws {
        let window = LoomViewWindow(size: size)
        let view = LoomView(document: try LoomCompiler.compile("ScrollView(anchor: .bottom) { VStack(spacing: 0) { for i in range(30) key i { Rect().frame(width: 240, height: 40) } } }.id(\"feed\").fillWidth().fillHeight()"), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.frame(size, scale: 1, time: 1)
        let feed = try XCTUnwrap(view.scrollElement(id: "feed"))
        XCTAssertEqual(screen.shownOffset(of: feed).y, 1080)
        feed.rendered = false; screen.hostedPage?.isAwake = true; feed.settleScroll(at: 300)
        XCTAssertEqual(screen.hostedPage?.settle(), true)
        XCTAssertEqual(screen.shownOffset(of: feed).y, 300)
    }
}
#endif

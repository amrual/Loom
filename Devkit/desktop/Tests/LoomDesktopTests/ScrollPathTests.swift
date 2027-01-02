@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class ScrollPathTests: XCTestCase {
    private static let size = CGSize(width: 200, height: 300)

    private func screen(_ views: String, rightToLeft: Bool = false) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile("""
        state y = 0
        state turned = false
        on turn() { withAnimation(1) { turned = !turned } }
        ZStack(alignment: .topLeading) {
            ScrollView(offset: $y) { Rect().frame(height: 2000).fillWidth().onTap { emit("page") } }.fillWidth().fillHeight().id("scroll")
            \(views)
        }.fillWidth().fillHeight()
        """), title: "", size: Self.size, state: [:], rightToLeft: rightToLeft)
        screen.clock.uptime = { 0 }
        screen.frame(Self.size, scale: 1, time: 0)
        return screen
    }

    private func scroll(_ screen: Screen, to offset: CGFloat) throws {
        screen.wakeForReading()
        try XCTUnwrap(screen.element(withId: "scroll")).settleScroll(at: offset)
        screen.frame(Self.size, scale: 1, time: screen.clock.now + 0.001)
    }

    func testAPictureIsAskedForInItsNewSizeOnlyWhereThePathShowsIt() throws {
        let page = try screen("""
        Image("comes").frame(width: turned ? 80 : 40, height: 40).offset(y: 500).scrollPath(offset: 0, at: [0, 200], y: [500, 0])
        Image("goes").frame(width: turned ? 80 : 40, height: 40).scrollPath(offset: 0, at: [0, 200], y: [0, -300])
        """)
        try scroll(page, to: 200)
        var asked: [String: CGFloat] = [:]
        page.painter.images.host = { name, size in
            asked[name] = size.width
            return HostPicture(id: 0)
        }
        page.frame(Self.size, scale: 1, time: 1)
        XCTAssertTrue(page.runtime.handle("turn", []))
        for time in [1, 1.5] { page.frame(Self.size, scale: 1, time: time) }
        XCTAssertEqual(asked["comes"], 80)
        XCTAssertNotEqual(asked["goes"], 80)
    }
}

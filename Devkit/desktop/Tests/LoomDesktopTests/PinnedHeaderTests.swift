@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class PinnedHeaderTests: XCTestCase {
    private let size = CGSize(width: 200, height: 200)
    private var events: [String] = []

    private static func page(_ loops: String...) -> String {
        "state rows = []\nScrollView { List(spacing: 0) { \(loops.map { "for row in rows key row.id { \($0) }" }.joined(separator: "\n"))\n } }.fillWidth().fillHeight()"
    }

    private static func headed(_ header: String, row: String = ".onTap { emit(\"row\", row.id) }") -> String {
        "if row.head { \(header) } else { Rect().fillWidth().frame(height: 40)\(row) }"
    }

    private static func rows(_ sections: Int = 6, _ count: Int = 5) -> [String: Value] {
        ["rows": .list((0..<sections).flatMap { section in (0...count).map { .record(["id": .int(section * 100 + $0), "head": .bool($0 == 0)]) } })]
    }

    private func open(_ source: String, _ state: [String: Value] = PinnedHeaderTests.rows()) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: state)
        screen.hear { name, values in self.events.append(([name] + values.map(\.text)).joined(separator: " ")) }
        events = []
        show(screen)
        return screen
    }

    private func show(_ screen: Screen, at offset: CGFloat = 0) {
        jump(screen, to: offset)
        screen.frame(size, scale: 1, time: 0)
    }

    private func jump(_ screen: Screen, to offset: CGFloat) {
        let root: Element = screen.runtime.root
        screen.scrollActions.glide(root, by: offset - root.scrollOffset.y, animated: false, in: screen)
    }

    private func click(_ screen: Screen, _ y: Double, x: Double = 50) {
        screen.click(CGPoint(x: x, y: y), button: 0)
    }

    func testAClickBesideTheTextOfAWideHeaderReachesTheRow() throws {
        prepareDesktopText()
        let screen = try open(Self.page(Self.headed("Text(\"Head\").fillWidth().frame(height: 30).sticky()")))
        show(screen, at: 100)
        click(screen, 15, x: 5)
        XCTAssertEqual(events, [])
        click(screen, 15, x: 150)
        XCTAssertEqual(events, ["row 3"])
    }
}

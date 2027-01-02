@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class CubeTests: XCTestCase {
    private let size = CGSize(width: 200, height: 200)

    private final class HostedPage: LoomHostFramedControl {
        let view = LoomHostView(frame: .zero)
        var mountHost: LoomHost { view }
        init(_ color: LoomColor) { view.backgroundColor = color }
        func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
        func slotChanged(_ frame: CGRect) { view.frame = frame }
    }

    func testDesktopStageCollectsHostedStoryPagesFollowingCube() throws {
        DesktopStage.install()
        defer { Desktop.leaveStage() }
        prepareDesktopText()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        var clock = LoomHostMotion.now()
        LoomHostMotion.now = { clock }
        let stageSize = CGSize(width: 900, height: 700)
        let window = LoomViewWindow(size: stageSize)
        let doc = try LoomCompiler.compile("""
        state progress = 0.0
        state settle = true
        ZStack(alignment: .topLeading) {
            for page in ["a", "b"] key page {
                Media("page:" + page).frame(width: 900, height: 700).backface(false)
            }
        }.frame(width: 900, height: 700).cube(["progress": progress, "direction": "left", "settle": settle, "box": [270, 20, 360, 640]])
        """)
        let view = LoomView(document: doc, frame: window.root.bounds, media: { element, _ in
            HostedPage(element.style.image == "page:a" ? .loomSRGB(red: 1, green: 0, blue: 0, alpha: 1) : .loomSRGB(red: 0, green: 0, blue: 1, alpha: 1))
        }, trust: .app)
        window.root.addSubview(view)
        let stage = try DesktopStage(window, title: "Stories")
        stage.show()
        stage.arrange(in: stageSize, scale: 1, time: clock)
        view.updateNow()
        func placedPages() -> [[String: Value]] {
            stage.draw(in: stageSize, at: clock)
            return (stage.screen.runtime.value(of: "views")?.asList ?? []).compactMap(\.fields).filter { !($0["fill"]?.asString ?? "").isEmpty && $0["hosts"] == .bool(false) }
        }
        let start = placedPages()
        XCTAssertEqual(start.count, 1)
        let startFirst = try XCTUnwrap(start.first)
        XCTAssertEqual(startFirst["scaleX"]?.asDouble ?? 0, 1, accuracy: 1e-4)
        XCTAssertEqual(startFirst["opacity"]?.asDouble ?? 0, 1, accuracy: 1e-4)

        view.runtime.set("settle", .bool(false))
        view.runtime.set("progress", .double(0.5))
        view.updateNow()
        let mid = placedPages()
        XCTAssertEqual(mid.count, 2)
        for item in mid {
            XCTAssertLessThan(item["scaleX"]?.asDouble ?? 1, 0.85)
            XCTAssertEqual(item["opacity"]?.asDouble ?? 0, 0.5, accuracy: 1e-4)
        }

        view.runtime.set("settle", .bool(true))
        view.runtime.set("progress", .double(1.0))
        view.updateNow()
        let settling = placedPages()
        XCTAssertEqual(settling.count, 2)
        clock += 0.1
        let advanced = placedPages()
        XCTAssertEqual(advanced.count, 2)
        XCTAssertNotEqual(advanced.map { $0["opacity"] }, settling.map { $0["opacity"] })
        clock += 0.2
        let end = placedPages()
        XCTAssertEqual(end.count, 1)
        let endFirst = try XCTUnwrap(end.first)
        XCTAssertNotEqual(startFirst["fill"], endFirst["fill"])
        XCTAssertEqual(endFirst["scaleX"]?.asDouble ?? 0, 1, accuracy: 1e-4)
        XCTAssertEqual(endFirst["opacity"]?.asDouble ?? 0, 1, accuracy: 1e-4)
        XCTAssertEqual(LoomHostMotion.isRunning(in: window), LoomHostMotion.isRunning(in: LoomViewWindow(size: stageSize)))
    }
}

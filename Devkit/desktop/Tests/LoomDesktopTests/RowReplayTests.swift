@testable import LoomDesktop
import CLoomHost
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class RowReplayTests: OpenStageTestCase {
    func testARowThatScrolledAwayLetsGoOfASecret() throws {
        let size = CGSize(width: 120, height: 200)
        window = LoomViewWindow(size: size)
        let source = "ScrollView { for n in \(Array(0..<20)) key n { VStack { Text(\"\").secretText(\"code\").frame(width: 80, height: 30) } } }.fillWidth().fillHeight()"
        let view = try LoomView(document: LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        stage = try DesktopStage(window, title: "Secret")
        stage.show()
        let screen = try XCTUnwrap(view.surface as? Screen)
        view.setSecretText("a1234", for: "code")
        var texts: [UInt32] = [], kept: [UInt32]?
        ledSteps([
            {
                var rows = screen.runtime.pageSession?.handle?.observe([.string("mountedRowCount")])
                XCTAssertEqual(rows?.count(), 20)
                let page = screen.hostedPage?.handle ?? 0
                texts = (0..<21).map { loom_text_private_block(page, $0) }.filter { $0 != 0 }
                loom_host_send_scroll(60, 60, 0, -200)
            },
            {},
            { view.setSecretText(nil, for: "code") },
            {},
            {},
            { kept = texts.filter { loom_text_ascent($0) > 0 } },
        ])
        XCTAssertEqual(texts.count, 20)
        XCTAssertEqual(kept, [])
    }
}

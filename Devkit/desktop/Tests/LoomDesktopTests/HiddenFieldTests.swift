@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class HiddenFieldTests: DesktopTextTestCase {
    private let ways = ["click", "app"]
    private let secure = [(".secure(hidden)", ", text: $word"), (".secure(hidden)", "")]
    private let role = [(".secretField(hidden ? \"key\" : \"\")", ""), (".secretField(hidden ? \"key\" : \"\").secure(hidden)", "")]

    private func page(_ modifiers: String, _ binding: String, _ way: String, then: @escaping (Screen) -> Void = { _ in }) throws -> Screen {
        let screen = try open("state hidden = false\nstate word = \"\"\nVStack { TextField(\"Input\"\(binding))\(modifiers).id(\"field\").fillWidth(); TextField(\"Other\").id(\"other\").fillWidth() }")
        let e = try element(screen, "field")
        let typed = { self.draw(screen); self.type("open", screen); then(screen) }
        if way == "click" {
            try pressLed(screen, [screen.window(e).apply(CGPoint(x: 30, y: e.frame.height / 2))], size, then: typed)
        } else {
            XCTAssertTrue(screen.focus(on: "field"))
            typed()
        }
        return screen
    }

    private func draw(_ screen: Screen) { for _ in 0..<2 { screen.frame(size, scale: 1, time: 0) } }

    private func type(_ text: String, _ screen: Screen) {
        for letter in text { screen.type(String(letter)) }
        draw(screen)
    }

    private func hide(_ hidden: Bool, _ screen: Screen) {
        screen.runtime.set("hidden", .bool(hidden))
        draw(screen)
    }

    private func length(_ screen: Screen) -> Int { screen.accessNodes().first?.value.count ?? -1 }

    func testAPageThatClosesWhileItsFieldIsHiddenLeavesNothing() throws {
        for (modifiers, binding) in secure + role {
            for way in ways {
                let name = "\(modifiers) \(binding) \(way)"
                weak var closed: Screen?
                weak var texts: FieldTexts?
                func visit() throws {
                    let screen = try page(modifiers, binding, way) {
                        self.hide(true, $0)
                        $0.unfocus()
                    }
                    (closed, texts) = (screen, screen.painter.texts)
                }
                try visit()
                XCTAssertNil(closed, name)
                XCTAssertNil(texts, name)
                let next = try page(modifiers, binding, way)
                XCTAssertEqual(length(next), 4, name)
            }
        }
    }
}

func pressLed(_ screen: Screen, _ points: [CGPoint], _ size: CGSize, secondary: Bool = false, then: @escaping () -> Void) throws {
    let page = try XCTUnwrap(screen.leadPage()), shown = Desktop.screen
    Desktop.screen = screen
    defer { Desktop.screen = shown }
    loom_host_open_window(0, "Loom", Float(size.width), Float(size.height), false, false, page)
    var next = 0
    _ = try captureData(size, step: { _ in
        if next < points.count { for kind: UInt32 in 0...2 { loom_host_send_mouse(kind, Float(points[next].x), Float(points[next].y), secondary, 1) } }
        if next == points.count { then() }
        next += 1
        return next < points.count + 2
    })
}

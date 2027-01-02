import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class BoxModelRenderTests: XCTestCase {
    func render(_ source: String, trust: LoomTrust = .untrusted) throws -> (LoomMacPageView, NSWindow) {
        let view = try openPage(source, width: 300, height: 400, trust: trust, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    func testLineHeightMatchesWebKit() throws {
        let (view, window) = try render("""
        VStack(alignment: .leading) {
            Text("Ag\\nAg\\nAg").font(size: 15).lineHeight(1.3).id("a")
            Text("Ag\\nAg\\nAg").font(size: 14).lineHeight(1.6).id("b")
            Text("Ag").font(size: 12).lineHeight(points: 20).id("c")
            Text("Ag").font(size: 14).id("plain")
        }
        """)
        let fonts = TextSystem(theme: .light)
        let a = element(view, id: "a"), b = element(view, id: "b"), c = element(view, id: "c")
        XCTAssertEqual(a.frame.height, 58.5, accuracy: 0.01)
        XCTAssertEqual(b.frame.height, 67.2, accuracy: 0.01)
        XCTAssertEqual(c.frame.height, 20, accuracy: 0.01)
        XCTAssertEqual(try XCTUnwrap(fonts.box(a, maxWidth: 300).origins.first?.y), 15.41, accuracy: 0.5)
        XCTAssertEqual(try XCTUnwrap(fonts.box(b, maxWidth: 300).origins.first?.y), 16.48, accuracy: 0.5)
        XCTAssertEqual(try XCTUnwrap(fonts.box(c, maxWidth: 300).origins.first?.y), 14.53, accuracy: 0.5)
        XCTAssertEqual(element(view, id: "plain").frame.height, 17)
        _ = window
    }

    func testFirstLineIndentReservesRoomForChatPreviewMedia() throws {
        let (view, window) = try render("""
        VStack {
            Text("one two three four five six")
                .font(size: 13).firstLineIndent(39).lineLimit(2).frame(width: 108).id("indented")
            Text("one two three four five six")
                .font(size: 13).lineLimit(2).frame(width: 108).id("plain")
        }
        """)
        let fonts = TextSystem(theme: .light)
        let indented = fonts.box(element(view, id: "indented"), maxWidth: 108)
        let plain = fonts.box(element(view, id: "plain"), maxWidth: 108)

        XCTAssertEqual(indented.origins.map { $0.x }, [39, 0])
        XCTAssertEqual(plain.origins.map { $0.x }, [0, 0])
        let indentedFirst = try XCTUnwrap(indented.lines.first)
        let plainFirst = try XCTUnwrap(plain.lines.first)
        XCTAssertLessThan(CTLineGetStringRange(indentedFirst).length, CTLineGetStringRange(plainFirst).length)
        let indentedLast = try XCTUnwrap(indented.lines.last)
        XCTAssertGreaterThan(CTLineGetTypographicBounds(indentedLast, nil, nil, nil), 69)
        XCTAssertLessThanOrEqual(indented.size.width, 108)
        _ = window
    }

    func testFirstLineIndentIsOnTheRightInARightToLeftInterface() throws {
        LoomPlatformView.setInterfaceRightToLeft(true)
        defer { LoomPlatformView.setInterfaceRightToLeft(false) }
        let (view, window) = try render("VStack { Text(\"one two three four five six\").font(size: 13).firstLineIndent(39).lineLimit(2).frame(width: 108).id(\"indented\") }")
        let box = TextSystem(theme: .light).box(element(view, id: "indented"), maxWidth: 108)
        let rooms = zip(box.lines, box.origins).map { box.size.width - $1.x - $0.metrics.inkWidth }
        XCTAssertEqual(rooms.count, 2)
        XCTAssertEqual(rooms[0], 39, accuracy: 0.01)
        XCTAssertEqual(rooms[1], 0, accuracy: 0.01)
        _ = window
    }

    func testAppLayerCanKeepAnUnclampedContinuousRadius() throws {
        let source = """
        state clamp = false
        VStack { Rect().frame(width: 100, height: 19).background("#ff0000").cornerRadius(10, curve: "continuous", clamp: clamp).clip().id("card") }
        """
        let (app, appWindow) = try render(source, trust: .app)
        let (untrusted, untrustedWindow) = try render(source)
        defer {
            appWindow.close()
            untrustedWindow.close()
        }
        let layer = try XCTUnwrap(element(app, id: "card").renderObject as? CALayer)
        XCTAssertEqual(layer.cornerRadius, 10)
        XCTAssertEqual(layer.cornerCurve, .continuous)
        XCTAssertEqual((element(untrusted, id: "card").renderObject as? CALayer)?.cornerRadius, 9.5)

        app.runtime.set("clamp", .bool(true))
        app.updateNow()
        XCTAssertEqual(layer.cornerRadius, 9.5)
    }
}

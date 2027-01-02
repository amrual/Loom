import AppKit
@testable import LoomCore
@testable import LoomCompiler
@testable import LoomTools
import LoomUI
import XCTest

final class PointerAnchorTests: XCTestCase {
    func testPointerTrackingCanFollowTheActiveApp() throws {
        let view = try openPage("Spacer()", width: 40, height: 40, encoded: true)
        view.updateTrackingAreas()
        XCTAssertTrue(view.trackingAreas.contains { $0.options.contains(.activeInKeyWindow) })
        view.tracksPointerInActiveApp = true
        XCTAssertTrue(view.trackingAreas.contains { $0.options.contains(.activeInActiveApp) })
        XCTAssertFalse(view.trackingAreas.contains { $0.options.contains(.activeInKeyWindow) })
    }

    func testHostTrackingPastTheBoundsHearsEntersAndDrags() throws {
        let view = try openPage("Spacer()", width: 40, height: 40, encoded: true)
        let rect = CGRect(x: -6, y: -6, width: 52, height: 66)
        view.pointerTrackingRects = [rect]
        XCTAssertFalse(view.trackingAreas.contains { $0.options.contains(.enabledDuringMouseDrag) })
        view.tracksPointerDuringDrag = true
        let area = try XCTUnwrap(view.trackingAreas.first { $0.rect == rect })
        XCTAssertTrue(area.options.contains(.enabledDuringMouseDrag))
        var points: [CGPoint?] = []
        view.onHostPointerMove = { points.append($0) }
        let enter = try XCTUnwrap(NSEvent.enterExitEvent(with: .mouseEntered, location: CGPoint(x: 20, y: -3), modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil, eventNumber: 0, trackingNumber: 0, userData: nil))
        view.mouseEntered(with: enter)
        XCTAssertEqual(points, [CGPoint(x: 20, y: 43)])
        let exit = try XCTUnwrap(NSEvent.enterExitEvent(with: .mouseExited, location: CGPoint(x: 20, y: -9), modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil, eventNumber: 0, trackingNumber: 0, userData: nil))
        view.mouseExited(with: exit)
        XCTAssertEqual(points, [CGPoint(x: 20, y: 43), nil])
    }

    func testSpanBackgroundPaddingZeroKeepsTheWordTogether() throws {
        let screen = """
        VStack(alignment: .leading) {
            Text { Span("Sakura "); Span("Fox").background(.accent); Span("es") }.id("padded")
            Text { Span("Sakura "); Span("Fox").background(.accent, padding: 0); Span("es") }.id("tight")
            Text { Span("Sakura "); Span("Fox").background(.accent, opacity: 0.3, padding: 2); Span("es") }.id("two")
            Text { Span("Sakura "); Span("Fox"); Span("es") }.id("plain")
            Text(spans: [["text": "Sakura "], ["text": "Fox", "background": "accent", "backgroundPadding": 0], ["text": "es"]]).id("data")
        }
        """
        let tests = """
        test "widths" {
            expect(element("tight").frame.width == element("plain").frame.width)
            expect(element("data").frame.width == element("plain").frame.width)
            expect(element("padded").frame.width == element("plain").frame.width + 8)
            expect(element("two").frame.width == element("plain").frame.width + 4)
        }
        """
        let url = try temporaryFolder()
        let file = url.appendingPathComponent("s.loom")
        try screen.write(to: file, atomically: true, encoding: .utf8)
        try tests.write(to: url.appendingPathComponent("s.test.loom"), atomically: true, encoding: .utf8)
        let report = try LoomDeveloperTools(trust: .app).test(file)
        XCTAssertEqual(report.failed, 0, "\(report.tests.compactMap(\.error))")
    }
}

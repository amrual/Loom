import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class VisibleRectHookTests: XCTestCase {
    func testReportsVisibleRectOnProgrammaticScrollsAndResizes() throws {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.borderless], backing: .buffered, defer: true)
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
        let view = try openPage("VStack { Rect().frame(width: 200, height: 1000) }", width: 200, height: 1000)
        var reported: [CGRect] = []
        view.onVisibleRectChange = { reported.append($0) }
        scroll.documentView = view
        XCTAssertEqual(reported, [])
        window.contentView = scroll
        XCTAssertEqual(reported.last, view.visibleRect)
        XCTAssertFalse(reported.isEmpty)
        let initial = reported.count

        scroll.contentView.scroll(to: NSPoint(x: 0, y: 300))
        XCTAssertEqual(reported.count, initial + 1)
        XCTAssertEqual(reported.last?.minY ?? 0, view.visibleRect.minY, accuracy: 0.5)
        XCTAssertEqual(reported.last, view.visibleRect)

        scroll.contentView.scroll(to: NSPoint(x: 0, y: 300))
        XCTAssertEqual(reported.count, initial + 1)

        scroll.setFrameSize(NSSize(width: 200, height: 60))
        XCTAssertEqual(reported.last?.height ?? 0, 60, accuracy: 0.5)
        XCTAssertEqual(reported.last, view.visibleRect)
        view.setFrameSize(NSSize(width: 200, height: 350))
        XCTAssertEqual(reported.last, view.visibleRect)

        view.onVisibleRectChange = nil
        let count = reported.count
        scroll.contentView.scroll(to: NSPoint(x: 0, y: 500))
        XCTAssertEqual(reported.count, count)

        var again: [CGRect] = []
        view.onVisibleRectChange = { again.append($0) }
        XCTAssertEqual(again.count, 1)
        view.removeFromSuperview()
        let removed = again.count
        scroll.contentView.scroll(to: NSPoint(x: 0, y: 0))
        XCTAssertEqual(again.count, removed)
    }

    func testReportsWhenAnIntermediateAncestorMoves() throws {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 200, height: 100), styleMask: [.borderless], backing: .buffered, defer: true)
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
        let document = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 1000))
        let row = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 60))
        let view = try openPage("VStack { Rect().frame(width: 200, height: 60) }", width: 200, height: 60)
        row.addSubview(view)
        document.addSubview(row)
        scroll.documentView = document
        window.contentView = scroll
        var reported: [CGRect] = []
        view.onVisibleRectChange = { reported.append($0) }
        XCTAssertEqual(reported.last, view.visibleRect)
        let count = reported.count
        row.setFrameOrigin(NSPoint(x: 0, y: 70))
        XCTAssertEqual(reported.count, count + 1)
        XCTAssertEqual(reported.last, view.visibleRect)
    }
}

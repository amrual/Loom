import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

private final class PointingWindow: NSWindow {
    var pointer = CGPoint.zero
    override var mouseLocationOutsideOfEventStream: NSPoint { pointer }
}

final class BusyModifierTests: LoomUITestCase {
    override func tearDown() {
        LoomMacPageView.busyAnnouncementDelay = 0.25
        super.tearDown()
    }

    private func makeView(_ body: String) throws -> LoomMacPageView {
        return shown(try openPage("""
        state taps = 0
        state rowTaps = 0
        state on = false
        state pending = false
        \(body)
        """, width: 400, height: 300, encoded: true))
    }

    private let row = """
    ZStack(alignment: .topLeading) {
        HStack {
            Text("Revoke").id("title")
            Spacer()
            Toggle(value: on).onTap { taps += 10 }.id("switch")
        }.frame(width: 300, height: 44).margin(leading: 20, top: 20).onTap { rowTaps += 1 }.busy(pending).id("row")
        Rect().frame(width: 32, height: 32).margin(leading: 20, top: 100).onTap { taps += 1 }.id("other")
    }
    """

    func testAnnouncesLoadingAfterTheDelayAndDoneAtTheEnd() throws {
        LoomMacPageView.busyAnnouncementDelay = 0.05
        let view = try makeView(row)
        var spoken: [String] = []
        view.busyAnnouncer = { spoken.append($0) }
        set(view, "pending", .bool(true))
        XCTAssertEqual(spoken, [])
        RunLoop.main.run(until: Date().addingTimeInterval(0.15))
        XCTAssertEqual(spoken, [LoomMacPageView.busyLoadingText])
        set(view, "pending", .bool(false))
        XCTAssertEqual(spoken, [LoomMacPageView.busyLoadingText, LoomMacPageView.busyDoneText])
    }

    @available(macOS 14.0, *)
    func testADirectPageAnnouncesLoadingAndDoneAndKeepsItsControlsFromMovingTheWindow() throws {
        LoomMacPageView.busyAnnouncementDelay = 0.05
        let document = try LoomCompiler.compile("state rowTaps = 0\nstate taps = 0\nstate on = false\nstate pending = false\n" + row)
        let app = LoomApplicationPage(id: "busy", document: document, context: LoomUIContext(theme: .light, localize: { $0 }), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 400, height: 300), trust: .app)
        let page = try XCTUnwrap(app.platformView as? LoomMacPageView), window = PointingWindow(contentRect: page.frame, styleMask: .borderless, backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView = page
        defer { app.page?.close(); window.close() }
        app.startSources()
        var spoken: [String] = []
        page.busyAnnouncer = { spoken.append($0) }
        for pending in [true, false] {
            app.set(["pending": .bool(pending)])
            page.updateNow()
            RunLoop.main.run(until: Date().addingTimeInterval(0.15))
            XCTAssertEqual(spoken, pending ? [LoomMacPageView.busyLoadingText] : [LoomMacPageView.busyLoadingText, LoomMacPageView.busyDoneText])
        }
        XCTAssertTrue(page.mouseDownCanMoveWindow)
        window.pointer = CGPoint(x: 30, y: 184)
        XCTAssertFalse(page.mouseDownCanMoveWindow)
    }

    func testAShortWaitAnnouncesNothing() throws {
        LoomMacPageView.busyAnnouncementDelay = 0.2
        let view = try makeView(row)
        var spoken: [String] = []
        view.busyAnnouncer = { spoken.append($0) }
        set(view, "pending", .bool(true))
        set(view, "pending", .bool(false))
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        XCTAssertEqual(spoken, [])
    }

    func testAHeldSpinnerStaysAliveUntilItsTokenIsReleased() {
        var states: [Bool] = []
        weak var binding: LoomSpinnerBinding?
        var release: (() -> Void)?
        autoreleasepool {
            let spinner = LoomSpinnerBinding { states.append($0) }
            binding = spinner
            release = spinner.holdToken()
        }
        XCTAssertNotNil(binding)
        XCTAssertEqual(states, [true])
        release?()
        release?()
        XCTAssertEqual(states, [true, false])
        XCTAssertNil(binding)
    }

    func testAModifierThatWasNeverTrueSkipsTheBusyScanUntilItTurnsTrue() throws {
        let view = try makeView(row)
        XCTAssertTrue(view.runtime.hasBusy)
        XCTAssertFalse(view.hasBusyElement)
        set(view, "pending", .bool(true))
        XCTAssertTrue(view.hasBusyElement)
        set(view, "pending", .bool(false))
        XCTAssertFalse(view.hasBusyElement)
    }

    func testAConstantBusyModifierIsBusyFromTheFirstUpdate() throws {
        let view = try makeView(row.replacingOccurrences(of: ".busy(pending)", with: ".busy(true)"))
        XCTAssertTrue(view.hasBusyElement)
        let rowElement = try XCTUnwrap(view.element(id: "row"))
        XCTAssertTrue(rowElement.style.busy)
    }

    func testDocumentsWithoutTheModifierDoNoBusyWork() throws {
        let view = try makeView(row.replacingOccurrences(of: ".busy(pending)", with: ""))
        XCTAssertFalse(view.runtime.hasBusy)
        XCTAssertFalse(view.hasBusyElement)
    }
}

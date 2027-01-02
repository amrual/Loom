import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable @_spi(LoomTools) import LoomUI

private final class PointerWindow: NSWindow {
    var cursor = CGPoint.zero
    override var mouseLocationOutsideOfEventStream: NSPoint { cursor }
}

final class HitOffsetTests: LoomUITestCase {
    private var boxes: [String: NSView] = [:]

    override func tearDown() {
        boxes = [:]
        super.tearDown()
    }

    private func makeView(_ source: String, window: NSWindow? = nil, trust: LoomTrust = .app, configure: (LoomMacPageView) -> Void = { _ in }) throws -> LoomMacPageView {
        let frame = NSRect(x: 0, y: 0, width: 300, height: 400)
        let window = window ?? NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let container = FlippedContainer(frame: frame)
        let view = openPage(document: try Document(data: LoomCompiler.compile(source).encoded()), frame: container.bounds, trust: trust)
        configure(view)
        view.media = { [weak self] e, _ in
            let box = EmptyControl()
            self?.boxes[e.style.image] = box.view
            return box
        }
        container.addSubview(view)
        window.contentView = container
        windows.append(window)
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private func event(_ type: NSEvent.EventType, _ view: LoomMacPageView, _ p: CGPoint) throws -> NSEvent {
        let window = try XCTUnwrap(view.window)
        return try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(p, to: nil), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: type == .mouseMoved ? 0 : 1, pressure: type == .leftMouseUp || type == .mouseMoved ? 0 : 1))
    }

    private func click(_ view: LoomMacPageView, _ p: CGPoint) throws {
        view.mouseDown(with: try event(.leftMouseDown, view, p))
        view.mouseUp(with: try event(.leftMouseUp, view, p))
    }

    func testThemeSwitchDoesNotRepeatTheRenderPass() throws {
        let view = try makeView(Self.fixture("hit-offset-theme-switch-keeps-pointer-backgrounds-in-the-new-palette"))
        view.mouseMoved(with: try event(.mouseMoved, view, CGPoint(x: 40, y: 18)))
        let originalRenders = view.renderPasses
        view.replaceTheme(.dark)
        XCTAssertEqual(view.renderPasses, originalRenders)
    }

    func testOnlyATrustedPageGivesTheWholeFrameOfAPartlyShownRow() throws {
        for (trust, height) in [(LoomTrust.app, CGFloat(80)), (.untrusted, 50)] {
            let frame = CGRect(x: 0, y: 0, width: 300, height: 200)
            let view = openPage(document: try LoomCompiler.compile(#"VStack { ScrollView { Button("Half") {}.frame(width: 100, height: 80).accessibilityUnclippedFrame() }.frame(width: 100, height: 50) }"#), frame: frame, trust: trust)
            let window = makeWindow(view, frame: frame)
            defer { window.close() }
            view.updateNow()
            func all(_ items: [Any]) -> [LoomAccessibilityElement] {
                items.compactMap { $0 as? LoomAccessibilityElement }.flatMap { [$0] + all($0.accessibilityChildren() ?? []) }
            }
            let row = try XCTUnwrap(all(view.accessibilityChildren() ?? []).first { $0.accessibilityLabel() == "Half" })
            XCTAssertEqual(row.accessibilityFrame().height, height)
            XCTAssertEqual(row.hitTestFrame().height, 50)
        }
    }

    func testAccessibilityTooltipAndTreeFramesAreDrawn() throws {
        let view = try makeView(Self.fixture("hit-offset-accessibility-tooltip-and-tree-frames-are-drawn"))
        let pill = try XCTUnwrap(view.element(id: "pill"))
        let drawn = CGRect(x: 150, y: 200, width: 60, height: 30)
        XCTAssertEqual(view.rect(of: pill), drawn)
        let window = try XCTUnwrap(view.window)
        let shown = window.convertToScreen(view.convert(drawn, to: nil))
        let spoken = try XCTUnwrap(view.accessibilityHitTest(NSPoint(x: shown.midX, y: shown.midY)) as? LoomAccessibilityElement)
        XCTAssertEqual(spoken.accessibilityLabel(), "Pill")
        XCTAssertEqual(spoken.hitTestFrame(), shown)
        let tree = view.agentTree(limit: 50)
        XCTAssertTrue(tree.contains { ($0["frame"] as? [Int]) == [150, 200, 60, 30] })
    }

    func testAnAboveNativesViewMovedWithOffsetTakesItsDrawnClicks() throws {
        let view = try makeView(Self.fixture("hit-offset-an-above-natives-view-moved-with-offset-takes-its-drawn-clicks"))
        let native = try XCTUnwrap(boxes["under"])
        let container = try XCTUnwrap(view.superview)
        func hit(_ p: CGPoint) -> NSView? { container.hitTest(container.convert(p, to: container.superview)) }
        XCTAssertNotNil(view.display.liftRoot)
        XCTAssertTrue(hit(CGPoint(x: 130, y: 210)) === view)
        XCTAssertTrue(hit(CGPoint(x: 10, y: 10)) === native)
        try click(view, CGPoint(x: 130, y: 210))
        XCTAssertEqual(int(view, "taps"), 1)
    }

    func testAnAboveNativesViewInsideAScrollMovedWithOffset() throws {
        let view = try makeView(Self.fixture("hit-offset-an-above-natives-view-inside-a-scroll-moved-with-offset")) {
            $0.aboveNativesInScrolls = true
        }
        let avatar = try XCTUnwrap(boxes["avatar"])
        func hit(_ p: CGPoint) -> NSView? { view.hitTest(view.convert(p, to: view.superview)) }
        XCTAssertNotNil(view.display.liftRoot)
        XCTAssertTrue(hit(CGPoint(x: 70, y: 92)) === view)
        XCTAssertTrue(hit(CGPoint(x: 30, y: 20)) === avatar)
        try click(view, CGPoint(x: 70, y: 92))
        XCTAssertEqual(int(view, "taps"), 1)
    }
}

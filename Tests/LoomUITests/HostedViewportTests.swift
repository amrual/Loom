import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class HostedViewportTests: XCTestCase {
    private final class Row: NSObject, NSAccessibilityRow {
        weak var host: LoomMacPageView?

        func accessibilityIndex() -> Int { 0 }
        func accessibilityFrame() -> NSRect { .zero }
        func accessibilityParent() -> Any? { host }
    }

    private func mount(_ source: String = """
    state label = "Before"
    VStack { Text(label).id("content") }
    """, trust: LoomTrust = .app) throws -> (LoomMacPageView, NSView, NSWindow) {
        _ = NSApplication.shared
        let document = try Document(data: LoomCompiler.compile(source).encoded())
        let frame = NSRect(x: 13, y: 27, width: 280, height: 180)
        let view = openPage(document: document, frame: frame, trust: trust)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 380, height: 280), style: [.titled])
        let parent = try XCTUnwrap(window.contentView)
        parent.addSubview(view)
        view.updateNow()
        return (view, parent, window)
    }

    func testMountAndDetachNotifyOnEitherSideOfWindowChange() throws {
        let (view, parent, window) = try mount()
        var trace: [String] = []
        defer {
            view.onWindowWillChange = nil
            view.onWindowChange = nil
        }
        view.onWindowWillChange = { [weak view, weak window] newWindow in
            if newWindow == nil {
                XCTAssertTrue(view?.window === window)
                trace.append("cancel")
            } else {
                XCTAssertNil(view?.window)
                XCTAssertTrue(newWindow === window)
                trace.append("prepare")
            }
        }
        view.onWindowChange = { [weak view] event in
            guard case .attachment(let attached) = event else { return }
            XCTAssertTrue(view?.window === attached)
            trace.append(attached == nil ? "detached" : "attached")
        }
        view.removeFromSuperview()
        parent.addSubview(view)
        XCTAssertEqual(trace, ["cancel", "detached", "prepare", "attached"])
    }

    func testResizeHostCanFlushItsStateInTheSameProjection() throws {
        let (view, _, window) = try mount()
        var trace: [String] = []
        view.onLiveResize = { event in
            switch event {
            case .began: trace.append("begin")
            case .ended: trace.append("end")
            }
        }
        let previous = view.frame.size
        let current = NSSize(width: 320, height: 210)
        let origin = view.frame.origin
        let passes = view.renderPasses
        view.onFrameSizeChange = { [weak view] oldSize, newSize in
            guard let view else { return XCTFail("Viewport released during resize") }
            XCTAssertEqual(oldSize, previous)
            XCTAssertEqual(newSize, current)
            XCTAssertEqual(view.frame.origin, origin)
            XCTAssertEqual(view.bounds.size, current)
            trace.append("resize")
            view.performPresentationUpdate {
                view.publish("label", .string("After"))
                view.updateNow()
            }
            XCTAssertEqual(view.renderPasses, passes + 1)
        }
        view.viewWillStartLiveResize()
        view.setFrameSize(current)
        view.setFrameSize(current)
        XCTAssertEqual(view.renderPasses, passes + 1)
        view.viewDidEndLiveResize()
        XCTAssertEqual(trace, ["begin", "resize", "end"])
        XCTAssertEqual(view.runtime.value(of: "label"), .string("After"))
        XCTAssertTrue(view.window === window)
    }

    func testResizePreservesAHistoryRowHeldAcrossAnInsertion() throws {
        let (view, _, window) = try mount("""
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.k { Rect().frame(height: 32).fillWidth() }
            }
        }.fillWidth().fillHeight()
        """)
        func row(_ key: Int) -> Value { .record(["k": .int(key)]) }
        view.publish("rows", .list((1...20).map { row($0) }))
        view.updateNow()
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 323, animated: false)
        let anchor = try XCTUnwrap(view.scrollPosition())
        let passes = view.renderPasses
        view.onFrameSizeChange = { [weak view] _, _ in
            guard let view else { return XCTFail("Viewport released during resize") }
            view.performPresentationUpdate {
                view.setScrollPosition(anchor, updateImmediately: false)
                XCTAssertTrue(view.runtime.applyListOps("rows", [.insert(at: 0, record: row(0))]))
                view.updateNow()
            }
            view.setScrollPosition(nil)
        }
        view.setFrameSize(NSSize(width: 310, height: 200))
        XCTAssertEqual(view.scrollPosition(), anchor)
        XCTAssertEqual(view.renderPasses, passes + 1)
        XCTAssertTrue(view.window === window)
    }

    func testHostedListKeepsSuppliedRowsInOrderAndIncludesOverlayOnce() throws {
        let (view, _, window) = try mount()
        let before = Row()
        let after = Row()
        before.host = view
        after.host = view
        let overlay = NSButton(frame: NSRect(x: 20, y: 20, width: 90, height: 32))
        overlay.title = "Overlay"
        view.addSubview(overlay)
        var isEnabled = true
        view.hostedAccessibilityList = LoomHostedAccessibilityList(
            isEnabled: { isEnabled },
            rows: { [before, after] },
            supplementaryViews: { [overlay] }
        )
        XCTAssertTrue(view.isAccessibilityElement())
        XCTAssertEqual(view.accessibilityRole(), .list)
        let children = try XCTUnwrap(view.accessibilityChildren())
        XCTAssertEqual(children.count, 3)
        XCTAssertTrue(children[0] as? Row === before)
        XCTAssertTrue(children[1] as? Row === after)
        let accessibleOverlay = try XCTUnwrap(NSAccessibility.unignoredChildren(from: [overlay]).first)
        XCTAssertTrue(children[2] as AnyObject === accessibleOverlay as AnyObject)
        XCTAssertEqual((accessibleOverlay as? NSAccessibilityProtocol)?.accessibilityRole(), .button)
        XCTAssertEqual(view.accessibilityRows()?.count, 2)
        XCTAssertEqual(view.accessibilityVisibleRows()?.count, 2)
        XCTAssertEqual(view.accessibilitySelectedRows()?.count, 0)
        XCTAssertTrue(before.accessibilityParent() as? LoomMacPageView === view)
        let rect = overlay.accessibilityFrame()
        let point = NSPoint(x: rect.midX, y: rect.midY)
        let hit = try XCTUnwrap(view.accessibilityHitTest(point))
        XCTAssertTrue(hit as AnyObject === accessibleOverlay as AnyObject)
        isEnabled = false
        XCTAssertFalse(view.isAccessibilityElement())
        XCTAssertNotEqual(view.accessibilityRole(), .list)
        XCTAssertNil(view.accessibilityParent())
        XCTAssertTrue(view.window === window)
    }

    func testAppKitFallbackReturnsLegacyChildrenWithTheListAdapterInstalled() throws {
        let (view, _, window) = try mount()
        let button = NSButton(frame: NSRect(x: 20, y: 20, width: 90, height: 32))
        button.title = "Legacy control"
        view.addSubview(button)
        view.usesAppKitAccessibility = true
        let rect = button.accessibilityFrame()
        let point = NSPoint(x: rect.midX, y: rect.midY)
        let appKitHit = view.accessibilityHitTest(point)
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [Row()] })
        XCTAssertFalse(view.isAccessibilityElement())
        XCTAssertNotEqual(view.accessibilityRole(), .list)
        let overlay = try XCTUnwrap(NSAccessibility.unignoredChildren(from: [button]).first)
        XCTAssertTrue(view.accessibilityChildren()?.contains { $0 as AnyObject === overlay as AnyObject } ?? false)
        let hit = view.accessibilityHitTest(point)
        XCTAssertTrue((hit as AnyObject?) === (appKitHit as AnyObject?))
        XCTAssertTrue(view.window === window)
    }

    func testUntrustedViewportCannotReplaceItsRenderedAccessibilityTree() throws {
        let (view, _, window) = try mount(trust: .untrusted)
        view.hostedAccessibilityList = LoomHostedAccessibilityList(rows: { [Row()] })
        XCTAssertFalse(view.isAccessibilityElement())
        XCTAssertFalse(view.accessibilityChildren()?.contains { $0 is Row } ?? true)
        XCTAssertTrue(view.window === window)
    }

    func testHorizontalClaimsAreOptInAtTheWindowPoint() throws {
        let (view, _, window) = try mount()
        let claimed = NSPoint(x: 72, y: 47)
        let other = NSPoint(x: 5, y: 5)
        XCTAssertFalse(view.consumesHorizontalScroll(atWindowPoint: claimed))
        view.horizontalScrollClaim = { $0 == claimed }
        XCTAssertTrue(view.consumesHorizontalScroll(atWindowPoint: claimed))
        XCTAssertFalse(view.consumesHorizontalScroll(atWindowPoint: other))
        view.horizontalScrollClaim = nil
        XCTAssertFalse(view.consumesHorizontalScroll(atWindowPoint: claimed))
        XCTAssertTrue(view.window === window)
    }
}

import AppKit
import XCTest
import LoomCompiler
import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class FloatingLayoutTests: XCTestCase {
    private func page(_ source: String = "Rect().fill(.background)") throws -> LoomMacPageView {
        openPage(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 320, height: 240), trust: .app)
    }

    private func preview(_ body: LoomMacPageView, in window: NSWindow) throws -> TestSheet {
        let preview = TestSheet(body, try LoomCompiler.compile(#"state modal = nil Media("modal:content").fillWidth().fillHeight().id("modal.content")"#), ["animated": false, "focus": .null, "keys": false])
        preview.open(in: window)
        return preview
    }

    private func host(_ page: LoomMacPageView) -> NSWindow {
        let window = makeWindow(page, frame: page.bounds)
        page.updateNow()
        addTeardownBlock { window.close() }
        return window
    }

    func testAPopoverLocationFollowsItsElementAndEndsWithIt() throws {
        let source = try page("""
        state shown = true
        state y = 200
        ZStack(alignment: .topLeading) {
            if shown { Rect().fill(.accent).frame(width: 20, height: 20).offset(x: 10, y: y).id("target") }
        }.background(.accent).fillWidth().fillHeight()
        """)
        _ = host(source)
        XCTAssertNil(source.popoverLocation("missing"))
        let held = try XCTUnwrap(source.popoverLocation("target"))
        XCTAssertEqual(held(), CGRect(x: 10, y: 200, width: 20, height: 20))
        source.runtime.set("y", .int(10))
        source.updateNow()
        XCTAssertEqual(held(), CGRect(x: 10, y: 10, width: 20, height: 20))
        source.isHidden = true
        XCTAssertNil(held())
        source.isHidden = false
        XCTAssertNotNil(held())
        source.runtime.set("shown", .bool(false))
        source.updateNow()
        XCTAssertNil(held())
        source.runtime.set("shown", .bool(true))
        source.updateNow()
        XCTAssertNil(held())
    }

    func testAPopoverLocationIsOnlyTheVisiblePartOfAScrolledAnchor() throws {
        let source = try page("""
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 0) {
                    Rect().frame(width: 20, height: 20).id("target")
                    Rect().frame(width: 20, height: 240)
                }
            }.frame(width: 100, height: 80).offset(x: 60, y: 80).id("list")
        }.fillWidth().fillHeight()
        """)
        _ = host(source)
        let list = try XCTUnwrap(source.element(id: "list"))
        let held = try XCTUnwrap(source.popoverLocation("target"))
        let top = source.rect(of: list).minY
        XCTAssertEqual(held()?.midY, top + 10)
        source.scroll(list, by: 10)
        XCTAssertEqual(held()?.midY, top + 5)
        source.scroll(list, by: 20)
        XCTAssertNil(held())
        XCTAssertNil(source.popoverLocation("target"))
        source.scroll(list, by: -30)
        XCTAssertNotNil(source.popoverLocation("target"))
    }

    func testPreviewDeclinesAccessibilityFocusUntilDetached() throws {
        let source = try page()
        let window = host(source)
        let body = try page("""
        VStack {
            KeyEntry(text: "1", selection: [0, 0]).id("entry")
            TimePicker(time: ["hours": 1, "minutes": 2]).id("time")
            CodeField(count: 4).id("code")
        }
        """)
        source.addSubview(body)
        body.updateNow()
        let fields = try ["entry", "time", "code"].map { id in
            let item = try XCTUnwrap(spokenElement(body, of: try XCTUnwrap(body.element(id: id))))
            let field = id == "entry" ? item : try XCTUnwrap(item.accessibilityChildren()?.first as? LoomAccessibilityElement)
            return (field, body)
        }
        XCTAssertTrue(fields.allSatisfy { $0.1.acceptsFirstResponder })
        let preview = try preview(body, in: window)
        for (field, responder) in fields {
            XCTAssertTrue(window.makeFirstResponder(source))
            XCTAssertFalse(responder.acceptsFirstResponder, String(describing: field))
            XCTAssertFalse(responder.becomeFirstResponder(), String(describing: field))
            field.setAccessibilityFocused(true)
            XCTAssertTrue(window.firstResponder === source)
        }
        preview.close()
        source.addSubview(body)
        for (field, responder) in fields {
            field.setAccessibilityFocused(true)
            XCTAssertTrue(window.firstResponder === responder, String(describing: field))
        }
    }

    func testPreviewLeavesKeysFocusAndHitsWithTheWindow() throws {
        let source = try page()
        let window = host(source)
        XCTAssertTrue(window.makeFirstResponder(source))
        let body = try page(#"TextField("Name").secretField("name").id("name")"#)
        let nested = try page(#"CodeField(count: 4).secretField("code").id("code")"#)
        let preview = try preview(body, in: window)
        XCTAssertFalse(body.acceptsFirstResponder)
        body.addSubview(nested)
        for (page, id) in [(body, "name"), (nested, "code")] {
            page.updateNow()
            XCTAssertTrue(page.secretField(id).isAttached)
            XCTAssertNil(page.firstTextInputResponder())
            XCTAssertNil(page.textInputResponder(id: id))
            XCTAssertFalse(page.focusField(id: id))
            XCTAssertFalse(page.secretField(id).focus())
            _ = page.automationKey("tab")
            page.secretField(id).submit()
            XCTAssertTrue(window.firstResponder === source)
        }
        for point in [CGPoint(x: 12, y: 10), CGPoint(x: 160, y: 120)] {
            XCTAssertTrue(source.hitTest(point) === source)
        }
        preview.close()
        XCTAssertNil(preview.view?.superview)
        XCTAssertNil(preview.sheet)
        body.removeFromSuperview()
        XCTAssertTrue(body.acceptsFirstResponder)
        XCTAssertNotNil(body.firstTextInputResponder())
        XCTAssertNotNil(nested.textInputResponder(id: "code"))
        XCTAssertTrue(window.firstResponder === source)
    }

    func testATitleMovesWithTheTrackOfItsCarrier() throws {
        let document = try LoomCompiler.compile(#"state run = 0 on retitle() { run = run + 1 } VStack { Text("Title").id("title"); Text("Other").id("other"); Rect().keyframes(opacity: run > 0 ? [0, 1] : [], duration: 0.2, restart: run).id("modal.motion.title") }"#)
        let page = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 320, height: 240), trust: .app)
        _ = host(page)
        ModalFrame(page).play("retitle", [], onto: ["title": ["title"]])
        XCTAssertEqual(["title", "other"].map { page.attachmentLayers(id: $0).map { $0.animationKeys() ?? [] } }, [[["loom.mirror.opacity"]], [[]]])
    }

    func testMorphKeepsTheOriginalContainerUntilTheNextUpdate() throws {
        let page = try page("""
        state shown = true
        state boxWidth = 80
        ZStack(alignment: .topLeading) {
            if shown { Rect().fill(.accent).frame(width: boxWidth, height: 40).id("modal.container") }
        }.fillWidth().fillHeight()
        """)
        let frame = ModalFrame(page), host = frame.box
        frame.open()
        func container() -> Element? { page.element(id: "modal.container") }
        let original = try XCTUnwrap(container())
        XCTAssertTrue(host.superview === page)
        XCTAssertTrue(host.element === original)

        frame.isMorphing = true
        frame.set(["shown": .bool(false)])
        XCTAssertNil(container())
        XCTAssertTrue(host.superview === page)
        XCTAssertTrue(host.element === original)
        frame.set(["shown": .bool(true)])
        let replacement = try XCTUnwrap(container())
        XCTAssertTrue(host.element === original)

        frame.isMorphing = false
        frame.set(["boxWidth": .int(120)])
        XCTAssertTrue(host.element === replacement)
        XCTAssertEqual(host.frame.width, 120)

        frame.set(["shown": .bool(false)])
        XCTAssertNil(host.superview)
        XCTAssertFalse(page.hasPresentedHost)
        frame.set(["shown": .bool(true)])
        let restored = try XCTUnwrap(container())
        XCTAssertTrue(host.superview === page)
        XCTAssertTrue(host.element === restored)
    }

    func testAPopoverLocationFollowsAWindowResizedInOneStep() throws {
        for fillsWindow in [true, false] {
            for width in [160, 600] as [CGFloat] {
                let source = try page("""
                HStack { Spacer(); Rect().frame(width: 40, height: 20).id("target") }.fillWidth()
                """)
                let window = host(source)
                if !fillsWindow {
                    let root = NSView(frame: source.bounds)
                    window.contentView = root
                    source.autoresizingMask = [.width, .height]
                    root.addSubview(source)
                    source.updateNow()
                }
                let held = try XCTUnwrap(source.popoverLocation("target"))
                window.setContentSize(NSSize(width: width, height: 240))
                RunLoop.current.run(until: Date().addingTimeInterval(0.05))
                XCTAssertEqual(held()?.maxX, width, "fills the window \(fillsWindow)")
                source.setFrameOrigin(NSPoint(x: 2000, y: 0))
                RunLoop.current.run(until: Date().addingTimeInterval(0.05))
                XCTAssertNil(held(), "the anchor left the window")
            }
        }
    }
}

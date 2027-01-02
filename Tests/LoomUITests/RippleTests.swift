import AppKit
import XCTest
import LoomCore
@testable import LoomUI

final class RippleTests: LoomUITestCase {
    private func pressableRow(_ modifiers: String, window: NSWindow) throws -> LoomMacPageView {
        let view = try openPage("""
        VStack(spacing: 0) {
            HStack { Text("Notifications") }.padding(h: 20).frame(height: 40).fillWidth().cornerRadius(6)\(modifiers)
                .onTap { emit("open") }.id("row")
        }
        """, width: 200, height: 40, theme: .light, trust: .app)
        window.contentView = view
        view.updateNow()
        return view
    }

    private func window() -> NSWindow { keepWindow(frame: NSRect(x: 0, y: 0, width: 200, height: 40)) }

    private func event(_ type: NSEvent.EventType, in view: LoomMacPageView, at point: CGPoint) throws -> NSEvent {
        let window = try XCTUnwrap(view.window)
        return try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil), modifierFlags: [], timestamp: 0,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1))
    }

    private func layers(_ view: LoomMacPageView, _ id: String = "row") throws -> [CALayer] {
        let layers = view.attachmentLayers(id: id)
        XCTAssertFalse(layers.isEmpty, id)
        return layers
    }

    private func ripples(_ view: LoomMacPageView, _ id: String = "row") throws -> [CALayer] {
        try layers(view, id).filter { clip in
            let item = clip.sublayers?.first
            let wave = item?.animation(forKey: "opacity") == nil ? item : item?.sublayers?.first
            return wave?.animation(forKey: "transform.scale") != nil
        }
    }

    func testButtonFeedbackAndCursorAreIndependentDefaults() throws {
        let window = window()
        let old = (LoomMacPageView.buttonPointer, LoomPlatformView.buttonFeedback)
        defer { (LoomMacPageView.buttonPointer, LoomPlatformView.buttonFeedback) = old }
        let p = CGPoint(x: 30, y: 20)
        let view = try pressableRow(".accessibility(\"Row\", role: \"button\")", window: window)
        func pointer(_ view: LoomMacPageView) throws -> UInt64? {
            var reply = try XCTUnwrap(view.session.handle?.observe([.string("pointer"), .double(p.x), .double(p.y), .bool(LoomMacPageView.buttonPointer)]))
            _ = try XCTUnwrap(reply.byte())
            return reply.integer(4)
        }
        LoomPlatformView.buttonFeedback = false
        LoomMacPageView.buttonPointer = true
        XCTAssertEqual(try pointer(view), 1)
        view.mouseDown(with: try event(.leftMouseDown, in: view, at: p))
        XCTAssertTrue(try ripples(view).isEmpty)
        view.mouseUp(with: try event(.leftMouseUp, in: view, at: p))
        LoomMacPageView.buttonPointer = false
        LoomPlatformView.buttonFeedback = true
        XCTAssertEqual(try pointer(view), UInt64(UInt32.max))
        view.mouseDown(with: try event(.leftMouseDown, in: view, at: p))
        XCTAssertEqual(try ripples(view).count, 1)
        view.mouseUp(with: try event(.leftMouseUp, in: view, at: p))
        let disabled = try pressableRow(".disabled(true)", window: window)
        LoomMacPageView.buttonPointer = true
        XCTAssertEqual(try pointer(disabled), UInt64(UInt32.max))
        disabled.mouseDown(with: try event(.leftMouseDown, in: disabled, at: p))
        XCTAssertTrue(try ripples(disabled).isEmpty)
    }

    func testExplicitHoverColorsAndRipplesSurviveDisablingFallbackFill() throws {
        let window = window()
        let old = (LoomMacPageView.buttonFeedback, LoomMacPageView.buttonHoverFallback)
        defer { (LoomMacPageView.buttonFeedback, LoomMacPageView.buttonHoverFallback) = old }
        LoomMacPageView.buttonFeedback = true
        LoomMacPageView.buttonHoverFallback = true
        let view = try pressableRow(".background(.accent).accessibility(\"Title\", role: \"button\")", window: window)
        let point = CGPoint(x: 30, y: 20)
        let host = try XCTUnwrap(layers(view).first)
        let plain = host.backgroundColor
        view.mouseMoved(with: try event(.mouseMoved, in: view, at: point))
        view.updateNow()
        XCTAssertNotEqual(host.backgroundColor, plain)
        LoomMacPageView.buttonHoverFallback = false
        view.mouseMoved(with: try event(.mouseMoved, in: view, at: CGPoint(x: -1, y: -1)))
        view.updateNow()
        view.mouseMoved(with: try event(.mouseMoved, in: view, at: point))
        view.updateNow()
        XCTAssertEqual(host.backgroundColor, plain)
        view.mouseDown(with: try event(.leftMouseDown, in: view, at: point))
        XCTAssertEqual(try ripples(view).count, 1)
        view.mouseUp(with: try event(.leftMouseUp, in: view, at: point))
        let explicit = try pressableRow(".hoverColor(.accent)", window: window)
        explicit.mouseMoved(with: try event(.mouseMoved, in: explicit, at: point))
        explicit.updateNow()
        XCTAssertEqual(try XCTUnwrap(layers(explicit).first).backgroundColor, LoomTheme.light.colorOrNil(.token("accent")))
    }

    func testRepaintingAHoveredButtonKeepsItsDefaultHighlight() throws {
        let window = window()
        let old = (LoomPlatformView.buttonFeedback, LoomPlatformView.buttonHoverFallback)
        defer { (LoomPlatformView.buttonFeedback, LoomPlatformView.buttonHoverFallback) = old }
        LoomPlatformView.buttonFeedback = true
        LoomPlatformView.buttonHoverFallback = true
        let highlight = LoomTheme.rgb(0xd0d0d0)
        var theme = LoomTheme.light
        theme.colors["highlight"] = highlight
        let view = try openPage("""
        state wide = false
        on widen() { wide = true }
        VStack(spacing: 0) {
            HStack { Text("Copy") }.frame(width: wide ? 180 : 120, height: 40).background(.accent).accessibility("Copy", role: "button")
                .onTap { emit("copy") }.id("row")
        }
        """, width: 200, height: 40, theme: theme, trust: .app)
        window.contentView = view
        view.updateNow()
        let host = try XCTUnwrap(layers(view).first)
        view.mouseMoved(with: try event(.mouseMoved, in: view, at: CGPoint(x: 100, y: 20)))
        view.updateNow()
        XCTAssertEqual(host.backgroundColor, highlight)
        XCTAssertTrue(view.handle("widen"))
        view.updateNow()
        XCTAssertEqual(host.bounds.width, 180)
        XCTAssertEqual(host.backgroundColor, highlight)
    }

    func testPressGrowsAClippedWaveFromThePointBelowTheContentAndReleaseFadesIt() throws {
        let window = window()
        let view = try pressableRow(".hoverColor(.highlight).ripple(.accent)", window: window)
        let row = try XCTUnwrap(view.element(id: "row"))
        XCTAssertTrue(try ripples(view).isEmpty)
        let point = CGPoint(x: 30, y: 20)
        view.mouseDown(with: try event(.leftMouseDown, in: view, at: point))
        let ripple = try XCTUnwrap(ripples(view).first)
        XCTAssertTrue(ripple.masksToBounds)
        XCTAssertEqual(ripple.frame, view.rect(of: row))
        XCTAssertEqual(ripple.cornerRadius, row.style.cornerRadius)
        XCTAssertEqual(ripple.opacity, 1)
        let wave = try XCTUnwrap(ripple.sublayers?.first)
        let grow = try XCTUnwrap(wave.animation(forKey: "transform.scale") as? CAKeyframeAnimation)
        XCTAssertEqual(grow.keyPath, "transform.scale")
        XCTAssertEqual(grow.duration, 0.65, accuracy: 0.0001)
        let disk = try XCTUnwrap(wave.sublayers?.first)
        let center = ripple.convert(CGPoint(x: disk.bounds.midX, y: disk.bounds.midY), from: disk)
        let expected = ripple.convert(point, from: view.layer)
        XCTAssertEqual(center.x, expected.x, accuracy: 0.5)
        XCTAssertEqual(center.y, expected.y, accuracy: 0.5)
        let dx = max(abs(expected.x - ripple.bounds.minX), abs(expected.x - ripple.bounds.maxX))
        let dy = max(abs(expected.y - ripple.bounds.minY), abs(expected.y - ripple.bounds.maxY))
        XCTAssertEqual(disk.frame.width / 2, hypot(dx, dy), accuracy: 0.5)
        let shown = try layers(view)
        let index = try XCTUnwrap(shown.firstIndex(of: ripple))
        XCTAssertTrue(shown.prefix(index).allSatisfy { LoomLayerOrder.isUnderlay($0) })

        view.mouseUp(with: try event(.leftMouseUp, in: view, at: point))
        let fade = try XCTUnwrap(ripples(view).first?.sublayers?.first)
        XCTAssertEqual(fade.opacity, 0)
        XCTAssertNotNil(fade.animation(forKey: "opacity"))
        XCTAssertFalse(view.windowPress != nil)
    }

    func testTheWaveKeepsUnevenCorners() throws {
        let window = window()
        let view = try pressableRow(".cornerRadius(bottomLeading: 2).ripple(.accent)", window: window)
        view.mouseDown(with: try event(.leftMouseDown, in: view, at: CGPoint(x: 30, y: 20)))
        let ripple = try XCTUnwrap(ripples(view).first)
        let shape = try XCTUnwrap((ripple.mask as? CAShapeLayer)?.path)
        XCTAssertFalse(shape.contains(CGPoint(x: 0.5, y: 0.5)))
        XCTAssertTrue(shape.contains(CGPoint(x: ripple.bounds.midX, y: ripple.bounds.midY)))
    }

    func testTheWaveKeepsContinuousCorners() throws {
        let window = window()
        let view = try pressableRow(".background(.accent).cornerRadius(10, curve: \"continuous\").ripple(.accent)", window: window)
        XCTAssertTrue(try XCTUnwrap(layers(view).first).loomContinuousCorners)
        view.mouseDown(with: try event(.leftMouseDown, in: view, at: CGPoint(x: 30, y: 20)))
        let ripple = try XCTUnwrap(ripples(view).first)
        XCTAssertEqual(ripple.cornerRadius, 10)
        XCTAssertTrue(ripple.loomContinuousCorners)
    }

    private func replaceableRow(window: NSWindow) throws -> LoomMacPageView {
        let view = try openPage("""
        state step = 0
        on next() { step = step + 1 }
        VStack(spacing: 0) {
            if step == 0 { HStack { Text("First") }.frame(width: 200, height: 40).background(.accent).clip().ripple(.accent).onTap { emit("first") }.id("first") }
            if step == 2 { HStack { Text("Second") }.frame(width: 200, height: 40).background(.accent).clip().ripple(.accent).onTap { emit("second") }.id("second") }
        }
        """, width: 200, height: 40, theme: .light, trust: .app)
        window.contentView = view
        view.updateNow()
        return view
    }

    private func showSecondRow(in view: LoomMacPageView, reusing layer: CALayer) throws {
        XCTAssertTrue(view.handle("next"))
        view.updateNow()
        view.updateNow()
        XCTAssertNil(view.element(id: "first"))
        XCTAssertTrue(view.handle("next"))
        view.updateNow()
        XCTAssertTrue(try XCTUnwrap(layers(view, "second").first) === layer)
    }

    func testAReusedLayerDropsTheWaveOfItsPreviousRow() throws {
        let window = window()
        let view = try replaceableRow(window: window)
        let point = CGPoint(x: 30, y: 20)
        for _ in 0..<2 {
            view.mouseDown(with: try event(.leftMouseDown, in: view, at: point))
            view.mouseUp(with: try event(.leftMouseUp, in: view, at: point))
        }
        XCTAssertFalse(try ripples(view, "first").isEmpty)
        let host = try XCTUnwrap(layers(view, "first").last)
        try showSecondRow(in: view, reusing: host)
        XCTAssertTrue(try ripples(view, "second").isEmpty)
    }

    func testReleasingAfterThePressedRowWasReplacedLeavesTheNextRowAlone() throws {
        let window = window()
        let view = try replaceableRow(window: window)
        let point = CGPoint(x: 30, y: 20)
        view.mouseDown(with: try event(.leftMouseDown, in: view, at: point))
        XCTAssertEqual(try ripples(view, "first").count, 1)
        let host = try XCTUnwrap(layers(view, "first").last)
        try showSecondRow(in: view, reusing: host)
        XCTAssertTrue(try ripples(view, "second").isEmpty)
        view.mouseUp(with: try event(.leftMouseUp, in: view, at: point))
        XCTAssertFalse(view.windowPress != nil)
        XCTAssertTrue(try ripples(view, "second").isEmpty)
        XCTAssertEqual(host.opacity, 1)
        view.mouseDown(with: try event(.leftMouseDown, in: view, at: point))
        XCTAssertEqual(try ripples(view, "second").count, 1)
        view.mouseUp(with: try event(.leftMouseUp, in: view, at: point))
    }

    func testWheelScrollingUnderAHeldPressCarriesNoWaveToAnotherListRow() throws {
        let window = keepWindow(frame: NSRect(x: 0, y: 0, width: 200, height: 200))
        let view = try openPage("""
        state items = map(range(0, 400), i => ["id": i])
        ScrollView {
            List(spacing: 0) {
                for it in items key it.id {
                    HStack { Text("Row") }.fillWidth().frame(height: 40).background(.accent).ripple(.accent).onTap { emit("open") }.id("row-\\(it.id)")
                }
            }
        }.frame(width: 200, height: 200)
        """, width: 200, height: 200, theme: .light, trust: .app)
        window.contentView = view
        view.updateNow()
        let point = CGPoint(x: 150, y: 60)
        let pressed = try XCTUnwrap(layers(view, "row-1").first)
        let scroll = try XCTUnwrap(view.firstScroll())
        view.mouseDown(with: try event(.leftMouseDown, in: view, at: point))
        XCTAssertEqual(try ripples(view, "row-1").count, 1)
        var rows: Set<String> = []
        for step in 0..<12 {
            view.scrollWheel(with: wheel(dy: -160, phase: step == 0 ? 1 : 2), at: point)
            _ = view.display.advance(to: Date().timeIntervalSince1970)
            view.updateNow()
            let range = view.visibleRows(within: scroll.style.id).map(\.index)
            XCTAssertFalse(range.isEmpty)
            guard let row = range.map({ "row-\($0)" }).first(where: { $0 != "row-1" && view.attachmentLayers(id: $0).contains(pressed) == true }) else { continue }
            rows.insert(row)
            XCTAssertTrue(try ripples(view, row).isEmpty, row)
        }
        XCTAssertFalse(rows.isEmpty)
        view.mouseUp(with: try event(.leftMouseUp, in: view, at: point))
        XCTAssertFalse(view.windowPress != nil)
    }

    func testRowsWithoutARippleOrDisabledRowsGrowNone() throws {
        let window = window()
        let plain = try pressableRow(".hoverColor(.highlight)", window: window)
        plain.mouseDown(with: try event(.leftMouseDown, in: plain, at: CGPoint(x: 30, y: 20)))
        XCTAssertTrue(try ripples(plain).isEmpty)
        plain.mouseUp(with: try event(.leftMouseUp, in: plain, at: CGPoint(x: 30, y: 20)))

        let disabled = try pressableRow(".ripple(.accent).disabled(true)", window: window)
        disabled.mouseDown(with: try event(.leftMouseDown, in: disabled, at: CGPoint(x: 30, y: 20)))
        XCTAssertTrue(try ripples(disabled).isEmpty)
    }
}

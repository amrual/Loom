#if DEBUG && os(macOS)
import AppKit
import LoomCore
@testable import LoomUI
import XCTest

final class RustPageRippleTests: RustPageTestCase {
    func testSegmentsAreMirroredAndClickedRightToLeftOnARustPage() throws {
        LoomMacPageView.setInterfaceRightToLeft(true); defer { LoomMacPageView.setInterfaceRightToLeft(false) }
        let points = stride(from: 30, to: 270, by: 4).flatMap { x in stride(from: 104, to: 136, by: 3).map { CGPoint(x: x, y: $0) } }
        try compareDrawing(#"state t = 0\#nVStack { Segments(titles: ["Media", "Old files"], binding: $t).frame(width: 240, height: 34) }"#, size: CGSize(width: 300, height: 240), at: points) { hand in
            for (x, index) in [(90, 1), (210, 0)] {
                try hand.send(.leftMouseDown, CGFloat(x), 120); try hand.send(.leftMouseUp, CGFloat(x), 120)
                XCTAssertEqual(hand.view.runtime.value(of: "t"), .int(index))
                try hand.look("chose \(index)", after: 2)
            }
        }
    }

    func testARippleGrowsAndFadesTheSameInBothEngines() throws {
        let rows = [
            ("menu row", ".frame(height: 40).fillWidth().hoverColor(\"#f1f1f1\").ripple(\"#c8c8c8\")", CGPoint(x: 60, y: 20)),
            ("round button", ".frame(width: 200, height: 40).background(\"#3390ec\").cornerRadius(20).ripple(\"#1f6fc0\")", CGPoint(x: 100, y: 12)),
            ("bubble", ".frame(width: 200, height: 40).background(\"#e0ffd0\").cornerRadius(topLeading: 4, topTrailing: 18, bottomTrailing: 10, bottomLeading: 0).ripple(\"#80c060\")", CGPoint(x: 196, y: 37)),
        ]
        let size = CGSize(width: 240, height: 120), moments = [0.03, 0.05, 0.08, 0.14, 0.4]
        let points = stride(from: 2, to: 240, by: 6).flatMap { x in stride(from: 2, to: 120, by: 6).map { CGPoint(x: x, y: $0) } }
        for (name, look, press) in rows {
            let source = """
            state taps = 0
            ScrollView { VStack(alignment: "leading", spacing: 0) {
                Rect().frame(height: 30).fillWidth().background("#ffffff")
                HStack { Rect().frame(width: 24, height: 24).background("#404040").cornerRadius(12); Spacer() }.padding(horizontal: 20)\(look).onTap { taps += 1 }.id("row")
            } }.background("#ffffff")
            """
            let seen = try compareDrawing(source, size: size, at: points, tolerance: 12, spare: 4) { hand in
                let frame = try hand.frame("row"), x = frame.minX + press.x, y = frame.minY + press.y
                try hand.send(.mouseMoved, x, y)
                try hand.look("\(name) over")
                hand.stopTime()
                try hand.send(.leftMouseDown, x, y)
                hand.showFrame()
                for (at, moment) in moments.enumerated() {
                    hand.passTime(moment)
                    try hand.look("\(name) wave \(at)", after: 0.02)
                }
                try hand.send(.leftMouseUp, x, y)
                for at in 0 ..< 3 {
                    hand.passTime(0.06)
                    try hand.look("\(name) fading \(at)", after: 0.02)
                }
                hand.passTime(0.5)
                try hand.look("\(name) gone")
            }
            XCTAssertEqual(Set(moments.indices.map { seen["\(name) wave \($0)"] }).count, moments.count, "\(name): the wave stands still")
            XCTAssertNotEqual(seen["\(name) fading 1"], seen["\(name) fading 0"])
            XCTAssertEqual(seen["\(name) gone"], seen["\(name) over"])
        }
    }

    func testAPageChangeDoesNotStopTheRipple() throws {
        let source = """
        state count = 0
        VStack(alignment: "leading", spacing: 0) {
            HStack { Rect().frame(width: 24 + count, height: 24).background("#404040"); Spacer() }.frame(height: 60).fillWidth().ripple("#80a0ff").onTap { count += 0 }.id("row")
        }.fillHeight().background("#ffffff")
        """
        let points = stride(from: 3, to: 240, by: 12).flatMap { x in [4, 30, 55].map { CGPoint(x: x, y: $0) } }
        let seen = try compareDrawing(source, size: CGSize(width: 240, height: 60), at: points, tolerance: 12, spare: 2) { hand in
            hand.stopTime()
            try hand.send(.leftMouseDown, 120, 30)
            hand.showFrame()
            hand.passTime(0.05)
            try hand.look("small", after: 0.02)
            set(hand.view, "count", .int(60))
            hand.passTime(0.05)
            try hand.look("changed", after: 0.02)
            hand.passTime(0.6)
            try hand.look("full", after: 0.02)
        }
        XCTAssertNotEqual(seen["changed"], seen["small"])
        XCTAssertNotEqual(seen["full"], seen["changed"])
    }
}
#endif

final class RippleTests: VisibleWindowTestCase {
    private func pressableRow(_ modifiers: String) throws -> LoomMacPageView {
        let view = try openPage("""
        VStack(spacing: 0) {
            HStack { Text("Notifications") }.padding(h: 20).frame(height: 40).fillWidth().cornerRadius(6)\(modifiers)
                .onTap { emit("open") }.id("row")
        }
        """, width: 200, height: 40, theme: .light, trust: .app)
        return shown(view)
    }

    private func layers(_ view: LoomMacPageView, _ id: String = "row") throws -> [CALayer] {
        view.updateNow()
        return view.attachmentLayers(id: id)
    }

    private func ripples(_ view: LoomMacPageView, _ id: String = "row") throws -> [CALayer] {
        try layers(view, id).filter { clip in
            let item = clip.sublayers?.first
            let wave = item?.animation(forKey: "opacity") == nil ? item : item?.sublayers?.first
            return wave?.animation(forKey: "transform.scale") != nil
        }
    }

    func testButtonFeedbackAndCursorAreIndependentDefaults() throws {
        let old = (LoomPlatformView.buttonPointer, LoomPlatformView.buttonFeedback)
        defer { (LoomPlatformView.buttonPointer, LoomPlatformView.buttonFeedback) = old }
        let p = CGPoint(x: 30, y: 20)
        let view = try pressableRow(".accessibility(\"Row\", role: \"button\")")
        func pointer(_ view: LoomMacPageView) throws -> UInt64? {
            var reply = try XCTUnwrap(view.session.handle?.observe([.string("pointer"), .double(p.x), .double(p.y), .bool(LoomPlatformView.buttonPointer)]))
            _ = try XCTUnwrap(reply.byte())
            return reply.integer(4)
        }
        LoomPlatformView.buttonFeedback = false
        LoomPlatformView.buttonPointer = true
        XCTAssertEqual(try pointer(view), 1)
        send(.leftMouseDown, to: view, p, at: 0)
        XCTAssertTrue(try ripples(view).isEmpty)
        send(.leftMouseUp, to: view, p, at: 0)
        LoomPlatformView.buttonPointer = false
        LoomPlatformView.buttonFeedback = true
        XCTAssertEqual(try pointer(view), UInt64(UInt32.max))
        send(.leftMouseDown, to: view, p, at: 0)
        XCTAssertEqual(try ripples(view).count, 1)
        send(.leftMouseUp, to: view, p, at: 0)
        let disabled = try pressableRow(".disabled(true)")
        LoomPlatformView.buttonPointer = true
        XCTAssertEqual(try pointer(disabled), UInt64(UInt32.max))
        send(.leftMouseDown, to: disabled, p, at: 0)
        XCTAssertTrue(try ripples(disabled).isEmpty)
    }

    func testExplicitHoverColorsAndRipplesSurviveDisablingFallbackFill() throws {
        let old = (LoomPlatformView.buttonFeedback, LoomPlatformView.buttonHoverFallback)
        defer { (LoomPlatformView.buttonFeedback, LoomPlatformView.buttonHoverFallback) = old }
        LoomPlatformView.buttonFeedback = true
        LoomPlatformView.buttonHoverFallback = true
        let view = try pressableRow(".background(.accent).accessibility(\"Title\", role: \"button\")")
        let point = CGPoint(x: 30, y: 20)
        let host = try XCTUnwrap(layers(view).first)
        let plain = host.backgroundColor
        send(.mouseMoved, to: view, point, at: 0)
        view.updateNow()
        XCTAssertNotEqual(host.backgroundColor, plain)
        LoomPlatformView.buttonHoverFallback = false
        send(.mouseMoved, to: view, CGPoint(x: -1, y: -1), at: 0)
        view.updateNow()
        send(.mouseMoved, to: view, point, at: 0)
        view.updateNow()
        XCTAssertEqual(host.backgroundColor, plain)
        send(.leftMouseDown, to: view, point, at: 0)
        XCTAssertEqual(try ripples(view).count, 1)
        send(.leftMouseUp, to: view, point, at: 0)
        let explicit = try pressableRow(".hoverColor(.accent)")
        send(.mouseMoved, to: explicit, point, at: 0)
        explicit.updateNow()
        XCTAssertEqual(try XCTUnwrap(layers(explicit).first).backgroundColor, LoomTheme.light.colorOrNil(.token("accent")))
    }

    func testRepaintingAHoveredButtonKeepsItsDefaultHighlight() throws {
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
        shown(view)
        let host = try XCTUnwrap(layers(view).first)
        send(.mouseMoved, to: view, CGPoint(x: 100, y: 20), at: 0)
        view.updateNow()
        XCTAssertEqual(host.backgroundColor, highlight)
        XCTAssertTrue(view.handle("widen"))
        view.updateNow()
        XCTAssertEqual(host.bounds.width, 180)
        XCTAssertEqual(host.backgroundColor, highlight)
    }

    func testPressGrowsAClippedWaveFromThePointBelowTheContentAndReleaseFadesIt() throws {
        let view = try pressableRow(".hoverColor(.highlight).ripple(.accent)")
        let row = try XCTUnwrap(view.element(id: "row"))
        XCTAssertTrue(try ripples(view).isEmpty)
        let point = CGPoint(x: 30, y: 20)
        send(.leftMouseDown, to: view, point, at: 0)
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

        send(.leftMouseUp, to: view, point, at: 0)
        let fade = try XCTUnwrap(ripples(view).first?.sublayers?.first)
        XCTAssertEqual(fade.opacity, 0)
        XCTAssertNotNil(fade.animation(forKey: "opacity"))
        XCTAssertNil(view.windowPress)
    }

    func testTheWaveKeepsUnevenCorners() throws {
        let view = try pressableRow(".cornerRadius(bottomLeading: 2).ripple(.accent)")
        send(.leftMouseDown, to: view, CGPoint(x: 30, y: 20), at: 0)
        let ripple = try XCTUnwrap(ripples(view).first)
        let shape = try XCTUnwrap((ripple.mask as? CAShapeLayer)?.path)
        XCTAssertFalse(shape.contains(CGPoint(x: 0.5, y: 0.5)))
        XCTAssertTrue(shape.contains(CGPoint(x: ripple.bounds.midX, y: ripple.bounds.midY)))
    }

    func testTheWaveKeepsContinuousCorners() throws {
        let view = try pressableRow(".background(.accent).cornerRadius(10, curve: \"continuous\").ripple(.accent)")
        XCTAssertTrue(try XCTUnwrap(layers(view).first).loomContinuousCorners)
        send(.leftMouseDown, to: view, CGPoint(x: 30, y: 20), at: 0)
        let ripple = try XCTUnwrap(ripples(view).first)
        XCTAssertEqual(ripple.cornerRadius, 10)
        XCTAssertTrue(ripple.loomContinuousCorners)
    }

    private func replaceableRow() throws -> LoomMacPageView {
        let view = try openPage("""
        state step = 0
        on next() { step = step + 1 }
        VStack(spacing: 0) {
            if step == 0 { HStack { Text("First") }.frame(width: 200, height: 40).background(.accent).clip().ripple(.accent).onTap { emit("first") }.id("first") }
            if step == 2 { HStack { Text("Second") }.frame(width: 200, height: 40).background(.accent).clip().ripple(.accent).onTap { emit("second") }.id("second") }
        }
        """, width: 200, height: 40, theme: .light, trust: .app)
        return shown(view)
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
        let view = try replaceableRow()
        let point = CGPoint(x: 30, y: 20)
        for _ in 0..<2 {
            send(.leftMouseDown, to: view, point, at: 0)
            send(.leftMouseUp, to: view, point, at: 0)
        }
        XCTAssertFalse(try ripples(view, "first").isEmpty)
        let host = try XCTUnwrap(layers(view, "first").last)
        try showSecondRow(in: view, reusing: host)
        XCTAssertTrue(try ripples(view, "second").isEmpty)
    }

    func testReleasingAfterThePressedRowWasReplacedLeavesTheNextRowAlone() throws {
        let view = try replaceableRow()
        let point = CGPoint(x: 30, y: 20)
        send(.leftMouseDown, to: view, point, at: 0)
        XCTAssertEqual(try ripples(view, "first").count, 1)
        let host = try XCTUnwrap(layers(view, "first").last)
        try showSecondRow(in: view, reusing: host)
        XCTAssertTrue(try ripples(view, "second").isEmpty)
        send(.leftMouseUp, to: view, point, at: 0)
        XCTAssertNil(view.windowPress)
        XCTAssertTrue(try ripples(view, "second").isEmpty)
        XCTAssertEqual(host.opacity, 1)
        send(.leftMouseDown, to: view, point, at: 0)
        XCTAssertEqual(try ripples(view, "second").count, 1)
        send(.leftMouseUp, to: view, point, at: 0)
    }

    func testWheelScrollingUnderAHeldPressCarriesNoWaveToAnotherListRow() throws {
        let view = try openPage("""
        state items = map(range(0, 400), i => ["id": i])
        ScrollView {
            List(spacing: 0) {
                for it in items key it.id {
                    HStack { Text("Row") }.fillWidth().frame(height: 40).background(.accent).ripple(.accent).onTap { emit("open") }.id("row-\\(it.id)")
                }
            }
        }.frame(width: 200, height: 200).id("list")
        """, width: 200, height: 200, theme: .light, trust: .app)
        shown(view)
        let point = CGPoint(x: 150, y: 60)
        let pressed = try XCTUnwrap(layers(view, "row-1").first)
        send(.leftMouseDown, to: view, point, at: 0)
        XCTAssertEqual(try ripples(view, "row-1").count, 1)
        var rows: Set<String> = []
        for step in 0..<12 {
            view.scrollWheel(with: wheel(dy: -160, phase: step == 0 ? 1 : 2), at: point)
            _ = view.display.advance(to: Date().timeIntervalSince1970)
            view.updateNow()
            XCTAssertGreaterThan(try XCTUnwrap(view.scrollView("list")).scrollOffset.y, 0)
            let range = view.visibleRows(within: "list").map(\.index)
            XCTAssertFalse(range.isEmpty)
            guard let row = range.map({ "row-\($0)" }).first(where: { $0 != "row-1" && view.attachmentLayers(id: $0).contains(pressed) == true }) else { continue }
            rows.insert(row)
            XCTAssertTrue(try ripples(view, row).isEmpty, row)
        }
        XCTAssertFalse(rows.isEmpty)
        send(.leftMouseUp, to: view, point, at: 0)
        XCTAssertNil(view.windowPress)
    }

}

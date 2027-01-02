import AppKit
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest
import LoomCoreAnimationCA

#if DEBUG
final class PageDrawingTests: VisibleWindowTestCase {
    private var sample = 0
    func nextSample() -> String {
        defer { sample += 1 }
        return "\(drawingName)-\(sample)"
    }

    func picturesFromSwift(_ key: String) throws -> [NSBitmapImageRep] {
        try (swiftDrawing(key) as [Data]).map { try XCTUnwrap(NSBitmapImageRep(data: $0)) }
    }

    func pieces(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(pieces) }
    private static let rows = Value.list((0 ..< 200).map { .record(["id": .int($0), "body": .string("row \($0)")]) })
    private static let covered = "state rows = []\nstate cards = []\nstate open = true\nZStack(alignment: .topLeading) { ScrollView { List(spacing: 0) { for item in rows key item.id { Text(item.body).frame(height: 40).fillWidth() } } }.id(\"back\"); if open { VStack { ScrollView { List(spacing: 0) { for item in rows key item.id { Text(item.body).frame(height: 40).fillWidth() } } }.id(\"sheet\").fillWidth().fillHeight() }.fillWidth().fillHeight().background(.background) }; for card in cards key card.id { ScrollView { List(spacing: 0) { for item in rows key item.id { Text(item.body).frame(height: 40).fillWidth() } } }.id(card.name).fillWidth().fillHeight().background(.background) } }"
    func mouse(_ view: LoomMacPageView, _ type: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat, clicks: Int = 1) throws {
        send(type, to: view, CGPoint(x: x, y: y), clicks: clicks, at: ProcessInfo.processInfo.systemUptime)
    }
    func click(_ view: LoomMacPageView, _ at: CGPoint, clicks: Int = 1) throws { for type in [.leftMouseDown, .leftMouseUp] as [NSEvent.EventType] { try mouse(view, type, at.x, at.y, clicks: clicks) } }

    func drag(_ view: LoomMacPageView, from: CGPoint, to: CGPoint) throws {
        send(.leftMouseDown, to: view, CGPoint(x: from.x, y: from.y), at: CACurrentMediaTime())
        try mouse(view, .leftMouseDragged, (from.x + to.x) / 2, (from.y + to.y) / 2)
        send(.leftMouseDragged, to: view, CGPoint(x: to.x, y: to.y), at: CACurrentMediaTime())
        send(.leftMouseUp, to: view, CGPoint(x: to.x, y: to.y), at: CACurrentMediaTime())
    }

    func picture(_ view: LoomMacPageView) throws -> NSBitmapImageRep {
        view.updateNow()
        view.layer?.sublayers?.forEach { $0.layoutIfNeeded() }
        CATransaction.flush()
        return try coreAnimationImage(of: try XCTUnwrap(view.layer))
    }

    func differing(_ a: NSBitmapImageRep, _ b: NSBitmapImageRep) throws -> Int {
        XCTAssertEqual([a.pixelsWide, a.pixelsHigh], [b.pixelsWide, b.pixelsHigh])
        var count = 0
        for y in 0 ..< min(a.pixelsHigh, b.pixelsHigh) {
            for x in 0 ..< min(a.pixelsWide, b.pixelsWide) {
                let one = try XCTUnwrap(a.colorAt(x: x, y: y)), other = try XCTUnwrap(b.colorAt(x: x, y: y))
                let most = max(abs(one.redComponent - other.redComponent), abs(one.greenComponent - other.greenComponent), abs(one.blueComponent - other.blueComponent))
                if most > 0.06 { count += 1 }
            }
        }
        return count
    }

    func wordPoint(in view: LoomMacPageView, id: String) throws -> CGPoint {
        let text = try XCTUnwrap(view.element(id: id)), box = try XCTUnwrap(view.text.box(text, maxWidth: text.frame.width)), frame = view.rect(of: text)
        let origin = TextLayer.origin(box, bounds: frame, inset: text.style.padding, align: text.style.textAlign)
        let x = CTLineGetOffsetForStringIndex(try XCTUnwrap(box.lines.first), 2, nil)
        return CGPoint(x: frame.minX + origin.x + box.origins[0].x + x, y: frame.minY + origin.y + box.size.height / 2)
    }

    func key(_ view: LoomMacPageView, _ code: UInt16, _ text: String = "", flags: NSEvent.ModifierFlags = []) throws {
        view.keyDown(with: try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: view.window?.windowNumber ?? 0,
                                                          context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code)))
    }

    private func startGlide(_ view: LoomMacPageView, dy: CGFloat, at point: CGPoint = CGPoint(x: 100, y: 100)) throws {
        let epoch = Date().timeIntervalSince1970 - CACurrentMediaTime()
        var clock = CACurrentMediaTime()
        for phase in [128, 1] + Array(repeating: 2, count: 9) + [4] as [Int64] {
            view.scrollWheel(with: try event(phase == 1 || phase == 2 ? dy : 0, phase: phase, at: clock), at: point)
            _ = view.display.advance(to: epoch + clock)
            clock += 1.0 / 120
        }
        for _ in 0..<3 {
            clock += 1.0 / 120
            _ = view.display.advance(to: epoch + clock)
        }
    }

    func testADividerIsDraggedByRust() throws {
        for wakes in [false, true] {
            var values: [Value?] = []
            let view = try shown(openPage(Self.fixture("divider-drag"), width: 240, height: 80, trust: .app))
            for (type, x) in [(.leftMouseDown, 104), (.leftMouseDragged, 105), (.leftMouseDragged, 134), (.leftMouseDragged, 230), (.leftMouseDragged, 150), (.leftMouseUp, 152), (.leftMouseDown, 150), (.leftMouseUp, 150)] as [(NSEvent.EventType, CGFloat)] {
                if wakes, x == 230 { _ = view.readElements() }
                try mouse(view, type, x, 40); view.updateNow()
                values += ["side", "taps", "ends"].map { view.value(of: $0) }
            }
            XCTAssertTrue(view.isLive)
            XCTAssertEqual(values.map { String(describing: $0) }, try swiftDrawing(nextSample()))
            XCTAssertEqual(values.suffix(3), [.double(148), .int(1), .int(1)])
        }
        try checkSameAsSwift(Self.fixture("divider-drag"), size: CGSize(width: 240, height: 80), [("held", true, { for (type, x) in [(.leftMouseDown, 104), (.leftMouseDragged, 150)] as [(NSEvent.EventType, CGFloat)] { try self.mouse($0, type, x, 40) } })])
    }

    func testTheHostTakesARightClickWithoutSwiftLayout() throws {
        let view = try shown(openPage("state n = 0\nRect().fillWidth().fillHeight().onMenu { n = n + 1 }", width: 100, height: 100, trust: .app))
        var takes = true; view.onHostSecondaryPointer = { _, _ in takes }
        for expected in [0, 1] { view.rightMouseDown(with: event(view, .rightMouseDown, CGPoint(x: 50, y: 50))); XCTAssertEqual(view.value(of: "n"), .int(expected)); takes = false }
        XCTAssertEqual(view.text.layouts, 0)
    }

    private func checkSameAsSwift(_ source: String, state: [String: Value] = [:], size: CGSize = CGSize(width: 240, height: 160), theme: LoomTheme = .light,
                                  _ steps: [(name: String, marks: Bool?, body: (LoomMacPageView) throws -> Void)]) throws {
        let swift = try picturesFromSwift(nextSample())
        let view = try shown(openPage(source, width: size.width, height: size.height, state: state, trust: .app))
        let window = try XCTUnwrap(view.window)
        window.orderFrontRegardless()
        view.replaceTheme(theme)
        _ = view.prepareScale(.init(percent: 100, backing: 1))
        view.updateNow()
        window.backgroundColor = theme.isDark ? .black : .white
        view.layer?.backgroundColor = window.backgroundColor?.cgColor
        XCTAssertEqual(swift.count, steps.count + 1)
        let first = try picture(view)
        XCTAssertLessThan(try differing(XCTUnwrap(swift.first), first), 12, "open")
        for (step, reference) in zip(steps, swift.dropFirst()) {
            try step.body(view)
            let frame = try picture(view)
            XCTAssertLessThan(try differing(reference, frame), 12, step.name)
            if let marks = step.marks { XCTAssertEqual(try differing(frame, first) > 100, marks, step.name) }
        }
        XCTAssertTrue(view.isLive)
    }

    func testCardGradientFollowsItsHostSpace() throws {
        for theme in [LoomTheme.light, .dark] {
            try checkSameAsSwift(Self.fixture("rust-card-space"), theme: theme, [
                ("unbound", nil, { $0.set("colored", .bool(true)); $0.updateNow() }),
                ("bound", true, { $0.setGradientSpace("card", offset: 0) { theme.color(nil, default: $0 < 60 ? "accent" : "text") } }),
                ("moved", true, { $0.setGradientSpace("card", offset: -40) { theme.color(nil, default: $0 < 60 ? "accent" : "text") } }),
                ("removed", nil, { $0.removeGradientSpace("card") }),
                ("plain", false, { $0.set("colored", .bool(false)); $0.updateNow() })
            ])
        }
    }

    func testSelectedLettersAreMarkedAsInSwift() throws {
        let words = "Some words to select in a text that needs more than one line"
        let page = { (text: String) in "state body = \"\(text)\"\nVStack(alignment: .leading) { Text(body).size(15).selectable().padding(6).background(\"#8080ff40\").id(\"t\") }.padding(12).fillWidth()" }
        func point(_ view: LoomMacPageView, _ x: CGFloat, _ y: CGFloat) throws -> CGPoint {
            let frame = view.absoluteFrame(try XCTUnwrap(view.element(id: "t")))
            return CGPoint(x: frame.minX + x, y: frame.minY + y)
        }
        let whole = { (view: LoomMacPageView) in try self.drag(view, from: point(view, 18, 14), to: point(view, 110, 40)) }
        for theme in [LoomTheme.light, .dark] {
            try checkSameAsSwift(page(words), theme: theme, [
                ("drag over two lines", true, whole),
                ("press elsewhere", false, { try self.drag($0, from: CGPoint(x: 200, y: 156), to: CGPoint(x: 200, y: 156)) }),
                ("two clicks", true, {
                    let place = try point($0, 60, 14)
                    for clicks in 1 ... 2 { try self.click($0, place, clicks: clicks) }
                }),
                ("another text", true, { $0.set("body", .string("Other words")); $0.updateNow() }),
            ])
        }
        try checkSameAsSwift(page("\u{5E9}\u{5DC}\u{5D5}\u{5DD} \u{5E2}\u{5D5}\u{5DC}\u{5DD} abc \u{5D8}\u{5E7}\u{5E1}\u{5D8} \u{5D0}\u{5E8}\u{5D5}\u{5DA} \u{5DE}\u{5D0}\u{5D5}\u{5D3} \u{5DC}\u{5D1}\u{5D7}\u{5D9}\u{5E8}\u{5D4}"), [("right to left", true, whole)])
        for place in ["Text(\"Some words\").size(15).selectable().id(\"t\").hoverColor(\"#ffd000\")", "VStack { Text(\"Some words\").size(15).selectable().id(\"t\") }.padding(6).hoverColor(\"#ffd000\")"] {
            try checkSameAsSwift("VStack(alignment: .leading) { \(place) }.padding(12).fillWidth()", [
                ("selected without the pointer", true, { view in
                    let word = try self.wordPoint(in: view, id: "t")
                    send(.leftMouseDown, to: view, word, clicks: 2, at: 1)
                    send(.leftMouseUp, to: view, word, clicks: 2, at: 1.1)
                    XCTAssertEqual(view.selectedPageText?.range, NSRange(location: 0, length: 4))
                    try self.leaveWindow(view)
                }),
                ("the pointer colours what is below it", true, { view in
                    let over = try point(view, 20, 8)
                    try self.mouse(view, .mouseMoved, over.x, over.y)
                    RunLoop.main.run(until: Date().addingTimeInterval(0.3))
                }),
            ])
        }
        try checkSameAsSwift(page(words), [("selected", true, whole), ("narrower", nil, { $0.setFrameSize(CGSize(width: 200, height: 160)); $0.updateNow() })])
    }

    func testTheMarkOfSelectedLettersMovesWithItsRow() throws {
        let rows = Value.list((0 ..< 60).map { .record(["id": .int($0), "body": .string("row \($0) with some words")]) })
        let source = "state rows = []\nScrollView { List(spacing: 4) { for row in rows key row.id { VStack { Text(row.body).selectable().id(\"t\\(row.id)\") }.padding(8).fillWidth().background(\"#e0f0e0\") } } }"
        let scroll = { (by: CGFloat) in { (view: LoomMacPageView) in view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: by, animated: false) } }
        try checkSameAsSwift(source, state: ["rows": rows], [
            ("selected", true, {
                let frame = $0.absoluteFrame(try XCTUnwrap($0.element(id: "t1")))
                try self.drag($0, from: CGPoint(x: frame.minX + 2, y: frame.midY), to: CGPoint(x: frame.minX + 80, y: frame.midY))
            }),
            ("scrolled", true, scroll(20)),
            ("back", true, scroll(0)),
            ("away", true, scroll(900)),
            ("cleared", false, { $0.clearTextSelection(inID: "t1"); try scroll(0)($0) }),
        ])
    }

    func testFocusAVisibleRowWithoutRealizingItsList() throws {
        let page = try shown(openPage(Self.fixture("rust-page-tab-reveal"), width: 300, height: 240, state: ["rows": Self.rows], trust: .app))
        page.window?.orderFrontRegardless()
        let before = page.text.layouts, expected = try picturesFromSwift("focus")
        for i in 0...6 {
            if i == 0 { page.scroll(try XCTUnwrap(page.firstScroll()), toOffset: 34) }
            try key(page, 48, "\t")
            page.updateNow()
            XCTAssertTrue(try XCTUnwrap(spokenElement(page) { $0.style.id == "r\(i)" }).isAccessibilityFocused())
            if i == 0 { XCTAssertEqual(page.value(of: "y")?.asDouble, 25) }
            XCTAssertLessThan(try differing(expected[i], picture(page)), 12, "row \(i)")
        }
        try key(page, 36, "\r"); XCTAssertEqual(page.value(of: "picked"), .int(6))
        try key(page, 53, "\u{1b}"); XCTAssertNil(page.session.handle?.observe([.string("tabRing")]))
        try key(page, 48, "\t"); XCTAssertNotNil(page.session.handle?.observe([.string("tabRing")]))
        page.set("rows", .list([])); page.updateNow(); XCTAssertNil(page.session.handle?.observe([.string("tabRing")]))
        XCTAssertEqual(page.text.layouts, before)
        XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
    }

    func testTheFocusRingIsShownAsInSwift() throws {
        let page = try Self.fixture("rust-page-focus")
        let tab = { (forward: Bool) in { (view: LoomMacPageView) in try self.key(view, 48, "\t", flags: forward ? [] : .shift) } }
        let scroll = { (by: CGFloat) in { (view: LoomMacPageView) in view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: by, animated: false) } }
        func move(_ id: String, _ flags: NSEvent.ModifierFlags = []) -> (LoomMacPageView) throws -> Void {
            { view in
                try self.key(view, 48, "\t", flags: flags); view.updateNow()
                XCTAssertTrue(try XCTUnwrap(self.spokenElement(view) { $0.style.id == id }).isAccessibilityFocused())
            }
        }
        for theme in [LoomTheme.light, .dark] {
            try checkSameAsSwift(page, theme: theme, [
                ("tab", true, move("b0")), ("next", true, move("b1")), ("shift-tab", true, move("b0", .shift)),
                ("return", true, { try self.key($0, 36, "\r"); XCTAssertEqual($0.value(of: "taps"), .int(1)) }),
                ("escape", false, { try self.key($0, 53, "\u{1b}"); XCTAssertNil($0.session.handle?.observe([.string("tabRing")])) }),
                ("first", true, tab(true)),
                ("second", true, tab(true)),
                ("first again", true, tab(false)),
                ("scrolled", true, scroll(30)),
                ("cut by the scroll view", true, scroll(16)),
                ("out of sight", true, scroll(200)),
                ("back", true, scroll(0)),
                ("lower", true, { $0.set("high", .int(25)); $0.updateNow() }),
                ("higher", true, { $0.set("high", .int(0)); $0.updateNow() }),
                ("no focus", false, { try self.key($0, 53, "\u{1b}") }),
            ])
        }
        let view = try shown(openPage(page, width: 240, height: 160, trust: .app))
        try key(view, 48, "\t")
        view.updateNow()
        let ring = try XCTUnwrap(pieces(try XCTUnwrap(view.layer)).first { $0.borderWidth > 0 && !$0.isHidden && $0.superlayer !== view.content })
        XCTAssertNotNil(ring.superlayer)
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 20, animated: false)
        try key(view, 53, "\u{1b}")
        view.updateNow()
        XCTAssertTrue(ring.isHidden || ring.superlayer == nil)
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 0, animated: false)
    }

    func testTheScrollBarIsShownAsInSwift() throws {
        let rows = "List(spacing: 0) { for i in range(60) key i { HStack { Text(\"Row \\(i)\") }.frame(height: 30).fillWidth().background(i % 2 == 0 ? \"#8080ff40\" : \"#ffffff00\") } }"
        let page = "state high = 20\nZStack(alignment: .topTrailing) { VStack(spacing: 0) { Rect().fill(\"#30a030\").frame(height: high).fillWidth(); ScrollView { \(rows) }.fillWidth().fillHeight() }.fillWidth().fillHeight(); Rect().fill(\"#ff8000\").frame(width: 30, height: 40) }.fillWidth().fillHeight()"
        func scroll(_ to: CGFloat) -> (LoomMacPageView) throws -> Void {
            { view in
                let scroll = try XCTUnwrap(view.firstScroll())
                let from = scroll.scrollOffset.y
                for y in Array(stride(from: from, to: to, by: to < from ? -80 : 80)) + [to] {
                    view.scroll(scroll, toOffset: y, flash: true)
                    settle()
                }
                view.updateNow()
                settle()
            }
        }
        for theme in [LoomTheme.light, .dark] {
            try checkSameAsSwift(page, theme: theme, [
                ("wheel", true, { view in
                    view.scrollWheel(with: wheel(dy: -30, phase: 1), at: CGPoint(x: 100, y: 100))
                    for _ in 0 ..< 3 { view.scrollWheel(with: wheel(dy: -30, phase: 2), at: CGPoint(x: 100, y: 100)) }
                    RunLoop.main.run(until: Date().addingTimeInterval(0.1))
                }),
                ("under what lies above the list", true, scroll(60)),
                ("middle", true, scroll(700)),
                ("lower list", true, { $0.set("high", .int(50)); $0.updateNow() }),
                ("moved again", true, scroll(760)),
            ])
            try checkSameAsSwift(page, theme: theme, [
                ("smaller", nil, { $0.setFrameSize(CGSize(width: 200, height: 140)); $0.updateNow() }),
                ("moved", nil, scroll(60)),
                ("pointer over it", nil, { view in
                    hoverPointer(view, CGPoint(x: 196, y: 100))
                    RunLoop.main.run(until: Date().addingTimeInterval(0.4))
                }),
            ])
        }
        try checkSameAsSwift("ScrollView { \(rows) }.scrollIndicators(false)", [("switched off", true, scroll(60))])
        let lined = "ScrollView { List(spacing: 0) { for i in range(60) key i { HStack { Spacer(); Rect().fill(\"#ff8000\").frame(width: 12, height: 20) }.frame(height: 30).fillWidth().background(\"#c0c0ff\").border(\"#000000\", bottom: 1) } } }.fillWidth().fillHeight()"
        try checkSameAsSwift(lined, [("over the last row with a line", true, scroll(1700))])
        try checkSameAsSwift("ScrollView { \(rows) }", [("page down", true, { try self.pageDown($0) })])
        try checkSameAsSwift("ScrollView { \(rows) }", [
            ("knob held", nil, { try self.mouse($0, .leftMouseDown, 236, 12); RunLoop.main.run(until: Date().addingTimeInterval(0.4)) }),
            ("knob dragged", true, { try self.mouse($0, .leftMouseDragged, 236, 80); settle() }),
            ("knob released", true, { try self.mouse($0, .leftMouseUp, 236, 80); settle() }),
        ])
    }

    private func pageDown(_ view: LoomMacPageView) throws {
        try key(view, 121)
        RunLoop.main.run(until: Date().addingTimeInterval(0.6))
    }

    func testKeysAndDragsShowTheScrollBarAtThePlacesOfSwift() throws {
        let source = "ScrollView { List(spacing: 0) { for i in range(60) key i { HStack { Text(\"Row \\(i)\") }.frame(height: 30).fillWidth() } } }"
        let keys: [(String, CGFloat, CGRect, (LoomMacPageView) throws -> Void)] = [
            ("page down", 136, CGRect(x: 235, y: 11.28, width: 3, height: 24), { try self.pageDown($0) }),
            ("page down again", 272, CGRect(x: 235, y: 22.56, width: 3, height: 24), { try self.pageDown($0) }),
        ]
        let pointer: [(String, CGFloat, CGRect, (LoomMacPageView) throws -> Void)] = [
            ("knob held", 0, CGRect(x: 231, y: 0, width: 7, height: 24), { try self.mouse($0, .leftMouseDown, 236, 12); settle() }),
            ("knob dragged", 820, CGRect(x: 231, y: 68, width: 7, height: 24), { try self.mouse($0, .leftMouseDragged, 236, 80); settle() }),
            ("knob released", 820, CGRect(x: 231, y: 68, width: 7, height: 24), { try self.mouse($0, .leftMouseUp, 236, 80); settle() }),
            ("press below the knob", 956, CGRect(x: 231, y: 79.28, width: 7, height: 24), {
                try self.mouse($0, .leftMouseDown, 236, 150); settle(); try self.mouse($0, .leftMouseUp, 236, 150)
                RunLoop.main.run(until: Date().addingTimeInterval(0.6))
            }),
        ]
        for steps in [keys, pointer] {
            let view = try shown(openPage(source, width: 240, height: 160, trust: .app))
            view.window?.orderFrontRegardless()
            let scroll = try XCTUnwrap(view.firstScroll())
            let root = try XCTUnwrap(view.layer)
            func layer() -> CALayer? { pieces(root).first { [3, 7, 14, 16].contains($0.bounds.width) && $0.bounds.height >= 24 && $0.backgroundColor != nil } }
            XCTAssertEqual(layer()?.opacity ?? 0, 0)
            for (name, offset, knob, step) in steps {
                layer()?.opacity = 0
                try step(view)
                view.updateNow()
                let place = "\(name)", bar = try XCTUnwrap(layer()), shown = bar.frame
                XCTAssertTrue(view.isLive, place)
                XCTAssertEqual(bar.opacity, name == "press below the knob" ? 0 : 1, place)
                XCTAssertEqual(scroll.scrollOffset.y, offset, accuracy: 0.5, place)
                XCTAssertEqual([shown.minX, shown.width, shown.height], [knob.minX, knob.width, knob.height], place)
                XCTAssertEqual(shown.minY, knob.minY, accuracy: 0.5, place)
            }
        }
        let view = try shown(openPage(source, width: 240, height: 160, trust: .app))
        view.window?.orderFrontRegardless()
        let scroll = try XCTUnwrap(view.firstScroll())
        try startGlide(view, dy: -7.5)
        XCTAssertEqual(view.shownScroll(in: scroll.style.id)?.glides, true)
        let bar = try XCTUnwrap(pieces(try XCTUnwrap(view.layer)).first { [3, 7, 14, 16].contains($0.bounds.width) && $0.bounds.height >= 24 && $0.backgroundColor != nil })
        bar.opacity = 0
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        view.stopScroll(in: "")
        XCTAssertGreaterThan(scroll.scrollOffset.y, 0)
        XCTAssertEqual(bar.opacity, 1, "glide")
    }

    func testTheScrollBarOfARustPageFadesOut() throws {
        let source = "state shown = true\nVStack { if shown { ScrollView { List(spacing: 0) { for i in range(120) key i { Text(\"Row \\(i)\").frame(height: 30) } } }.fillWidth().fillHeight() } }.fillWidth().fillHeight()"
        let view = try shown(openPage(source, width: 240, height: 160, trust: .app))
        view.window?.orderFrontRegardless()
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 300, flash: true)
        let layer = try XCTUnwrap(pieces(try XCTUnwrap(view.layer)).first { [3, 7, 14, 16].contains($0.bounds.width) && $0.bounds.height >= 24 && $0.backgroundColor != nil })
        let holder = try XCTUnwrap(layer.superlayer)
        XCTAssertFalse(holder === layer)
        var top: CALayer = holder
        while let next = top.superlayer, next !== view.renderer.root.superlayer { top = next }
        XCTAssertFalse(top === view.renderer.root)
        XCTAssertEqual(layer.opacity, 1)
        let spent = view.renderPasses
        _ = view.display.advance(to: Date().timeIntervalSince1970 + 5)
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        XCTAssertEqual(layer.opacity, 0)
        XCTAssertNotNil(layer.animation(forKey: "flash"))
        XCTAssertEqual(view.renderPasses, spent)
        view.set("shown", .bool(false)); view.updateNow()
        XCTAssertNil(holder.superlayer)
    }

    private static let nestedLists = """
    state high = 60
    ScrollView { VStack(spacing: 0) {
        Rect().fill("#30a030").frame(height: high).fillWidth()
        ScrollView { List(spacing: 0) { for i in range(60) key i { HStack { Text("Row \\(i)") }.frame(height: 30).fillWidth().onTap {} } } }.fillWidth().frame(height: 120)
        Rect().fill("#8080ff").frame(height: 900).fillWidth()
    } }.fillWidth().fillHeight()
    """

    private func checkBars(_ source: String, _ steps: [(name: String, body: (LoomMacPageView) throws -> Void)]) throws -> [[CGFloat]] {
        let asleep = try checkBars(source, awake: false, steps)
        XCTAssertEqual(asleep, try checkBars(source, awake: true, steps))
        return asleep
    }

    private func checkBars(_ source: String, awake: Bool, _ steps: [(name: String, body: (LoomMacPageView) throws -> Void)]) throws -> [[CGFloat]] {
        let view = try shown(openPage(source, width: 240, height: 160, trust: .app))
        view.window?.orderFrontRegardless()
        var states: [[CGFloat]] = []
        for step in steps {
            if step.name == "later" {
                _ = view.display.advance(to: Date().timeIntervalSince1970 + 5)
                RunLoop.main.run(until: Date().addingTimeInterval(0.3))
            }
            try step.body(view)
            view.updateNow()
            if awake { _ = view.readElements() }
            XCTAssertTrue(view.isLive, step.name)
            let layers = pieces(try XCTUnwrap(view.layer))
            states.append(view.elements(where: { $0.kind.isScroll }).flatMap { scroll -> [CGFloat] in
                let place = view.rect(of: scroll)
                let geometry = [place.minY, place.height, scroll.scrollOffset.y]
                let bar = layers.first {
                    guard [3, 7, 14, 16].contains($0.bounds.width), $0.bounds.height >= 24, $0.backgroundColor != nil else { return false }
                    let frame = $0.convert($0.bounds, to: view.layer)
                    return abs(frame.maxX - place.maxX + 2) <= 1 && place.contains(CGPoint(x: frame.midX, y: frame.midY))
                }
                guard let bar, bar.opacity > 0 else { return geometry }
                let shown = bar.convert(bar.bounds, to: view.layer)
                return geometry + [shown.minX, shown.minY, shown.width, shown.height]
            })
        }
        let reference: [[CGFloat]] = try swiftDrawing(nextSample())
        XCTAssertEqual(reference.count, steps.count)
        for (index, step) in steps.enumerated() {
            let (swift, rust) = (reference[index], states[index])
            let isSame = swift.count == rust.count && zip(swift, rust).allSatisfy { abs($0 - $1) < 0.51 }
            XCTAssertTrue(isSame, "\(step.name), awake \(awake): Swift \(swift), Rust \(rust)")
        }
        return states
    }

    private func leaveWindow(_ view: LoomMacPageView) throws {
        view.mouseExited(with: try XCTUnwrap(NSEvent.enterExitEvent(with: .mouseExited, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                                     windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, trackingNumber: 0, userData: nil)))
    }

    func testTheScrollBarClockDoesNotWaitForAnotherList() throws {
        let view = try shown(openPage(Self.nestedLists, width: 240, height: 160, trust: .app))
        view.scroll(try XCTUnwrap(view.firstScroll()), by: 10, flash: true)
        let layer = try XCTUnwrap(pieces(try XCTUnwrap(view.layer)).first { [3, 7, 14, 16].contains($0.bounds.width) && $0.bounds.height >= 24 && $0.backgroundColor != nil })
        _ = try checkBars(Self.nestedLists, awake: false, [("other list", { _ = $0.display.advance(to: Date().timeIntervalSince1970 + 5) }), ("later", { _ in })])
        let fade = try XCTUnwrap(layer.animation(forKey: "opacity"))
        XCTAssertGreaterThan(fade.beginTime, layer.convertTime(CACurrentMediaTime(), from: nil))
        XCTAssertEqual(try LoomUITests.rows("opacity", layer).at(0), 1)
    }

    func testTheScrollBarGetsWiderUnderThePointer() throws {
        func move(_ x: CGFloat, _ y: CGFloat) -> (LoomMacPageView) throws -> Void { { try self.mouse($0, .mouseMoved, x, y) } }
        let list = "ScrollView { List(spacing: 0) { for i in range(60) key i { HStack { Text(\"Row \\(i)\") }.frame(height: 30).fillWidth()TAP } } }.fillWidth().fillHeight()"
        for tap in ["", ".onTap {}"] {
            let shown = try checkBars(list.replacingOccurrences(of: "TAP", with: tap), [
                ("on a row", move(100, 80)), ("on the bar", move(236, 80)), ("lower on the bar", move(236, 100)), ("on a row again", move(100, 100)),
                ("later", { _ in }), ("on the hidden bar", move(236, 60)), ("out of the window", leaveWindow), ("later", { _ in }),
            ])
            XCTAssertEqual(shown.map { $0.count >= 6 ? $0[5] : 0 }, [0, 7, 7, 3, 0, 7, 3, 0])
        }
        let scrolled: (LoomMacPageView) throws -> Void = { view in view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 20) }
        let nested = try checkBars(Self.nestedLists, [
            ("inner bar", move(236, 100)), ("outer bar", move(236, 40)), ("inner bar again", move(236, 100)), ("scrolled", scrolled),
            ("moved off", move(100, 100)), ("just above the inner bar", move(236, 38)), ("on the inner bar", move(236, 42)), ("last line of the inner bar", move(236, 158)),
            ("out of the window", leaveWindow), ("later", { _ in }),
        ])
        XCTAssertEqual(nested.map { $0.contains(7) }, [true, true, true, true, false, true, true, true, false, false])
    }

    func testTheBarOfAnInnerListIsDraggedWhereThePageShowsIt() throws {
        let outer = 0, inner = 1
        func scroll(_ index: Int, _ to: CGFloat) -> (LoomMacPageView) throws -> Void { { view in view.scroll(view.elements(where: { $0.kind.isScroll })[index], toOffset: to, animated: false) } }
        func press(_ type: NSEvent.EventType, _ y: CGFloat) -> (LoomMacPageView) throws -> Void { { try self.mouse($0, type, 236, y); settle() } }
        let shown = try checkBars(Self.nestedLists, [
            ("open", { _ in }), ("inner scrolled", scroll(inner, 90)), ("outer scrolled", scroll(outer, 20)),
            ("pressed", press(.leftMouseDown, 52)), ("dragged", press(.leftMouseDragged, 72)), ("released", press(.leftMouseUp, 72)),
            ("header changed", { $0.set("high", .int(40)); $0.updateNow() }),
            ("pressed again", press(.leftMouseDown, 45)), ("dragged again", press(.leftMouseDragged, 55)), ("released again", press(.leftMouseUp, 55)),
            ("both scrolled", { try scroll(inner, 300)($0); try scroll(outer, 10)($0) }),
        ])
        XCTAssertEqual(shown[2], [0, 160, 20, 40, 120, 90])
        XCTAssertGreaterThan(try XCTUnwrap(shown[4].dropFirst(5).first), 300)
        for look in [".offset(y: 12)", ".scale(0.5)"] {
            let moved = Self.nestedLists.replacingOccurrences(of: ".frame(height: 120)\n", with: ".frame(height: 120)\(look)\n")
            XCTAssertNotEqual(moved, Self.nestedLists)
            _ = try checkBars(moved, [
                ("open \(look)", { _ in }), ("outer scrolled \(look)", scroll(outer, 20)), ("inner scrolled \(look)", { view in
                    let selected = view.elements(where: { $0.kind.isScroll })[inner]
                    view.scroll(selected, toOffset: 90, flash: true)
                }), ("on the bar \(look)", { try self.mouse($0, .mouseMoved, look.contains("scale") ? 176 : 236, 80) }),
            ])
        }
    }

    func testAPointerThatMovesOnARustPageDoesNotStepThePage() throws {
        let view = try shown(openPage(Self.nestedLists, width: 240, height: 160, trust: .app))
        try mouse(view, .mouseMoved, 100, 20)
        let spent = view.renderPasses
        for x in [CGFloat(100), 236] { for y in stride(from: CGFloat(10), to: 150, by: 10) { try mouse(view, .mouseMoved, x, y) } }
        XCTAssertEqual(view.renderPasses, spent)
    }

    func testAClosedSheetGivesItsScrollBarBack() throws {
        func scroll(_ id: String, _ to: CGFloat) -> (LoomMacPageView) throws -> Void {
            { view in
                let list = try XCTUnwrap(view.element(id: id))
                view.scroll(list, toOffset: to, flash: true); settle()
            }
        }
        func open(_ on: Bool) -> (LoomMacPageView) throws -> Void { { $0.set("open", .bool(on)); $0.updateNow(); settle() } }
        try checkSameAsSwift(Self.covered, state: ["rows": Self.rows], size: CGSize(width: 300, height: 400), [
            ("sheet scrolled", true, scroll("sheet", 300)), ("sheet closed", nil, open(false)), ("list behind scrolled", true, scroll("back", 500)),
            ("sheet open again", nil, open(true)), ("sheet scrolled again", true, scroll("sheet", 200)),
        ])
        let view = try shown(openPage(Self.covered, width: 300, height: 400, state: ["rows": Self.rows], trust: .app))
        try scroll("sheet", 300)(view)
        let sheet = try XCTUnwrap(view.element(id: "sheet"))
        let holder = try XCTUnwrap(view.layers(of: sheet)?.drawn.first {
            [3, 7].contains($0.bounds.width) && $0.backgroundColor != nil && sheet.frame.intersects($0.convert($0.bounds, to: view.layer))
        })
        XCTAssertEqual(try LoomUITests.rows("opacity", holder).at(0), 1)
        XCTAssertNotNil(holder.superlayer)
        try open(false)(view)
        XCTAssertNil(holder.superlayer)
        try scroll("back", 500)(view)
        let back = try XCTUnwrap(pieces(try XCTUnwrap(view.layer)).first { [3, 7, 14, 16].contains($0.bounds.width) && $0.bounds.height >= 24 && $0.backgroundColor != nil })
        XCTAssertNotNil(back.superlayer?.superlayer)
        XCTAssertEqual(try LoomUITests.rows("opacity", back).at(0), 1)
    }

    func testTheScrollBarStaysWhenTheSwiftTreeIsBuiltLater() throws {
        let source = "state rows = []\nScrollView { List(spacing: 0) { for row in rows key row { Text(\"Row \\(row)\").frame(height: 30).fillWidth() } } }"
        let view = try shown(openPage(source, width: 240, height: 160, state: ["rows": .list((0 ..< 60).map { .int($0) })], trust: .app))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 300, flash: true)
        let bar = try XCTUnwrap(pieces(try XCTUnwrap(view.layer)).first { [3, 7, 14, 16].contains($0.bounds.width) && $0.bounds.height >= 24 && $0.backgroundColor != nil })
        let knob = bar.frame, holder = try XCTUnwrap(bar.superlayer)
        XCTAssertEqual(try LoomUITests.rows("opacity", bar).at(0), 1)
        XCTAssertNotNil(view.readElements())
        XCTAssertTrue(view.firstScroll() === scroll)
        XCTAssertTrue(pieces(try XCTUnwrap(view.layer)).first { [3, 7, 14, 16].contains($0.bounds.width) && $0.bounds.height >= 24 && $0.backgroundColor != nil } === bar)
        XCTAssertNotNil(holder.superlayer)
        XCTAssertEqual(try LoomUITests.rows("opacity", bar).at(0), 1)
        XCTAssertEqual(bar.frame, knob)
    }

    func testALongerSelectionLeavesThePageAsItIs() throws {
        let view = try shown(openPage("VStack { Text(\"Some words to select\").selectable().id(\"t\") }.padding(20)", width: 240, height: 80, trust: .app))
        let element = try XCTUnwrap(view.element(id: "t"))
        let box = view.text.box(element, maxWidth: element.frame.width)
        let line = try XCTUnwrap(box.lines.first)
        let start = CGPoint(x: element.frame.minX + box.origins[0].x + 1, y: element.frame.midY)
        send(.leftMouseDown, to: view, CGPoint(x: start.x, y: start.y), at: CACurrentMediaTime())
        try mouse(view, .leftMouseDragged, start.x + CTLineGetOffsetForStringIndex(line, 4, nil), start.y)
        view.updateNow()
        XCTAssertEqual(view.selectedPageText?.range, NSRange(location: 0, length: 4))
        func marks(_ layer: CALayer) -> [CAShapeLayer] { (layer.sublayers ?? []).flatMap { ($0 as? CAShapeLayer).map { [$0] } ?? marks($0) } }
        let root = try XCTUnwrap(view.layer)
        let mark = try XCTUnwrap(marks(root).first), first = try XCTUnwrap(mark.path?.boundingBox)
        let spent = view.renderPasses
        try mouse(view, .leftMouseDragged, start.x + CTLineGetOffsetForStringIndex(line, 15, nil), start.y)
        XCTAssertEqual(view.selectedPageText?.range, NSRange(location: 0, length: 15))
        XCTAssertTrue(marks(root).first === mark)
        XCTAssertGreaterThan(try XCTUnwrap(mark.path?.boundingBox).width, first.width * 2)
        XCTAssertEqual(view.renderPasses, spent)
        try mouse(view, .leftMouseUp, start.x + CTLineGetOffsetForStringIndex(line, 15, nil), start.y)
        view.clearTextSelection(inID: "t")
        view.updateNow()
        XCTAssertTrue(marks(root).isEmpty)
    }

    private func lastText(_ view: LoomMacPageView) throws -> [CGImage] {
        func picture(_ layer: CALayer) -> CGImage? { layer.contents.flatMap { CFGetTypeID($0 as CFTypeRef) == CGImage.typeID ? ($0 as! CGImage) : nil } }
        func texts(_ layer: CALayer) -> [[CGImage]] {
            guard layer.opacity > 0, !layer.isHidden else { return [] }
            if let own = picture(layer) { return [[own]] }
            let layers = layer.sublayers ?? [], strips = layers.filter { picture($0) != nil }.sorted { $0.frame.minY < $1.frame.minY }.compactMap(picture)
            return strips.count > 2 && Set(strips.map(\.width)).count == 1 ? [strips] : layers.flatMap(texts)
        }
        return try XCTUnwrap(view.layer.map(texts)?.last)
    }

    private func whole(_ pictures: [CGImage]) throws -> (width: Int, height: Int, bytes: Data) {
        let image = try XCTUnwrap(StreamedText.join(pictures, space: LoomRasterSpace.sRGB))
        return (image.width, image.height, try XCTUnwrap(image.dataProvider?.data) as Data)
    }

    private func words(_ text: String, _ style: [String: Value] = [:]) -> Value { .record(LoomRecord(style.merging(["text": .string(text)]) { $1 })) }

    private let answerPage = "state answer = []\nScrollView(anchor: .bottom) { VStack(spacing: 8) { Text(\"above\") Text(spans: answer).markdown(.rich).font(size: 14) } }"

    func testOnlyChangedHostTextPaintsWhenRegistrationsAreReplaced() throws {
        let scope = UUID().uuidString, registry = LoomHostText.shared, palette = LoomTheme.light.identity
        defer { registry.removeScope(scope) }
        func layout(_ text: String) throws -> LoomHostTextLayout {
            try XCTUnwrap(TextSystem.shapeAttributedText(NSAttributedString(string: text, attributes: [.font: NSFont.systemFont(ofSize: 13)]), maxWidth: 240, alignment: .leading)).withPaletteIdentity(palette)
        }
        let caption = try layout("Read   more").withEmojis([(NSRange(location: 5, length: 1), "123", CGRect(x: 33, y: 0, width: 14, height: 14))])
        let date = try layout("edited   13:48")
        func row(_ tick: Int, highlight: Bool = false) throws -> Value {
            let link = "\(scope)/true.\(tick).\(highlight)"
            let body = caption.withLinks([(NSRange(location: 0, length: 4), link)], paletteIdentity: palette)
            let stamp = highlight ? date.withFills([(CGRect(x: 0, y: 0, width: 20, height: 2), NSColor.red.cgColor)]) : date
            return .list(try [layout(String(format: "00:%02d", 11 - tick)), body, stamp].enumerated().map { i, text in
                let id = "\(link).\(i)"
                return .record(["id": .int(i), "morph": .bool(i > 0), "spans": LoomHostText.spans(id: id, generation: registry.register(id, text), text: text.string as String)])
            })
        }
        let view = try shown(openPage(Self.fixture("rust-page-host-tick"), width: 260, height: 180, state: ["row": row(0)], images: FakeImageSource(), trust: .app))
        let root = try XCTUnwrap(view.layer), counter = RedrawCounter(root)
        let point = try wordPoint(in: view, id: "caption")
        for tick in 1...10 {
            view.set("row", try row(tick))
            view.updateNow()
            counter.sample(root)
            XCTAssertEqual(counter.count, tick)
            XCTAssertEqual(view.link(at: point)?.target, "\(scope)/true.\(tick).false")
        }
        view.set("row", try row(10, highlight: true))
        view.updateNow()
        counter.sample(root)
        XCTAssertEqual(counter.count, 11)
        XCTAssertTrue(view.isLive)
    }

    func testAGrowingTextDrawsOnlyItsNewEndUnderRust() throws {
        let long = (0 ..< 170).map { words("the answer goes on with more words and a mark ", ["weight": .string($0 % 5 == 0 ? "bold" : "regular")]) }
        var grown = [long]
        for n in 0 ..< 13 { grown.append(grown[n] + [n % 4 == 3 ? words("code ", ["code": .bool(true)]) : words("more words ")]) }
        var changed = grown[13]
        changed[120] = words("another part in the middle ", ["italic": .bool(true)])
        let steps = grown + [changed, Array(changed.prefix(140)), [words("short")], long]
        let ours = try autoreleasepool { () -> [[CGImage]] in
            TextRasterizer.shared.purge()
            let view = try shown(openPage(answerPage, width: 320, height: 400, state: ["answer": .list(steps[0])], trust: .app))
            return try steps.enumerated().map { n, step in
                if n > 0 { view.set("answer", .list(step)); view.updateNow() }
                XCTAssertTrue(view.isLive, "step \(n)")
                return try lastText(view)
            }
        }
        let dimensions: [[Int]] = try swiftDrawing("grown")
        var first = Data()
        for n in steps.indices {
            let image = try whole(ours[n]), shared = dimensions[n][2]
            XCTAssertEqual([image.width, image.height], Array(dimensions[n].prefix(2)))
            let recorded = try first.prefix(shared) + swiftPixels("grown-\(n)", count: image.bytes.count - shared)
            XCTAssertEqual(image.bytes, recorded, "step \(n)")
            if n == 0 { first = recorded }
        }
        for n in 2 ..< grown.count {
            let drawn = ours[n].filter { new in !ours[n - 1].contains { $0 === new } }
            XCTAssertGreaterThan(ours[n].reduce(0) { $0 + $1.height }, 4 * StreamedText.bandHeight, "step \(n)")
            XCTAssertLessThanOrEqual(drawn.reduce(0) { $0 + $1.height }, 2 * StreamedText.bandHeight, "step \(n)")
        }
    }

    func testATextThatCrossesTheHeightOfStripsShowsWhatAFreshPageShows() throws {
        let size = CGSize(width: 320, height: 400), limit = 4 * StreamedText.bandHeight
        func answer(_ count: Int) -> Value { .list([words(String(repeating: "the answer goes on with more words ", count: count))]) }
        let counts = Array(stride(from: 50, through: 260, by: 15)) + [50, 60, 245, 255, 265]
        let view = try shown(openPage(answerPage, width: size.width, height: size.height, state: ["answer": answer(counts[0])], trust: .app))
        var pieces: [Int] = [], heights: [Int] = []
        for count in counts {
            view.set("answer", answer(count)); view.updateNow()
            let ours = try lastText(view)
            TextRasterizer.shared.purge()
            let fresh = try shown(openPage(answerPage, width: size.width, height: size.height, state: ["answer": answer(count)], trust: .app))
            XCTAssertTrue(view.isLive, "\(count)"); XCTAssertEqual(fresh.isLive, true, "\(count)")
            let reference = try lastText(fresh)
            XCTAssertEqual(reference.count, 1, "\(count)")
            XCTAssertTrue(try whole(ours) == whole(reference), "\(count)")
            pieces.append(ours.count); heights.append(ours.reduce(0) { $0 + $1.height })
        }
        XCTAssertLessThanOrEqual(heights[0], limit); XCTAssertGreaterThan(heights[14], limit); XCTAssertLessThanOrEqual(heights[15], limit)
        for (count, height) in zip(pieces, heights) where height <= limit { XCTAssertEqual(count, 1) }
        XCTAssertGreaterThan(pieces[14], 4); XCTAssertGreaterThan(pieces[19], 4)
    }

    func testTheMarkOfASelectedTextStandsBelowItsStrips() throws {
        var spans = [Value.record(["text": .string(String(repeating: "the answer goes on with more words ", count: 220))])]
        let view = try shown(openPage("state answer = []\nScrollView(anchor: .bottom) { Text(spans: answer).font(size: 14).selectable().id(\"t\") }", width: 320, height: 400, state: ["answer": .list(spans)], trust: .app))
        spans.append(.record(["text": .string("more words")]))
        view.set("answer", .list(spans)); view.updateNow()
        let element = try XCTUnwrap(view.element(id: "t"))
        let box = view.text.box(element, maxWidth: element.frame.width)
        let end = try XCTUnwrap(box.lines.firstIndex { NSLocationInRange(7000, NSRange(location: CTLineGetStringRange($0).location, length: CTLineGetStringRange($0).length)) })
        let x = box.origins[end].x + CTLineGetOffsetForStringIndex(box.lines[end], 7000, nil)
        try drag(view, from: CGPoint(x: element.frame.minX + 1, y: element.frame.minY + box.origins[0].y), to: CGPoint(x: element.frame.minX + x, y: element.frame.minY + box.origins[end].y))
        view.updateNow()
        XCTAssertEqual(view.selectedPageText?.range, NSRange(location: 0, length: 7000))
        func marks(_ layer: CALayer) -> [CAShapeLayer] { (layer.sublayers ?? []).flatMap { ($0 as? CAShapeLayer).map { [$0] } ?? marks($0) } }
        let root = try XCTUnwrap(view.layer)
        let mark = try XCTUnwrap(marks(root).first), layers = try XCTUnwrap(mark.superlayer?.sublayers)
        XCTAssertGreaterThan(layers.count, 4)
        XCTAssertTrue(layers.first === mark)
    }

    func testAnAnswerGrowingAtItsEndGrowsInTheSameFrame() throws {
        let source = "state answer = []\nScrollView { Text(spans: answer).markdown(.rich).font(size: 14).id(\"text\") }"
        let view = openPage(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 260, height: 300), trust: .app, rendersInitially: false)
        view.text.sharedBoxes = nil
        shown(view)
        var spans = (0..<40).map { Value.record(["text": .string("A long answer in a narrow column, word \($0). "), "italic": .bool($0.isMultiple(of: 2))]) }
        view.set("answer", .list(spans)); view.updateNow()
        let height = try XCTUnwrap(view.pageRect(id: "text", skipHidden: false, layoutOnly: true)).height
        spans.insert(.record(["text": .string(String(repeating: "another line ", count: 20))]), at: spans.count - 1)
        view.set("answer", .list(spans)); view.updateNow()
        XCTAssertGreaterThan(try XCTUnwrap(view.pageRect(id: "text", skipHidden: false, layoutOnly: true)).height, height)
    }

    @available(macOS 26, *)
    private func glassContext(_ theme: LoomTheme, created: @escaping (NSGlassEffectContainerView) -> Void = { _ in }) -> LoomUIContext {
        var context = LoomUIContext(theme: theme, localize: { $0 })
        context.makeGlass = { spec in
            let glass = NSGlassEffectView()
            glass.cornerRadius = spec.radius
            glass.appearance = NSAppearance(named: theme.isDark ? .darkAqua : .aqua)
            return LoomHostedControl(glass)
        }
        context.makeGlassGroup = { spacing in
            let group = NSGlassEffectContainerView()
            group.wantsLayer = true; group.spacing = spacing
            group.contentView = LoomGlassHostView(frame: .zero)
            created(group)
            return LoomHostedControl(group)
        }
        return context
    }

    func testMaskedGlassDuringPanelOpeningAndCollapse() throws {
        guard #available(macOS 26, *) else { throw XCTSkip("needs Liquid Glass") }
        let source = try Self.fixture("rust-masked-glass")
        for theme in [LoomTheme.light, .dark] {
            for behind in [false, true] {
                let state: [String: Value] = ["dark": .bool(theme.isDark), "behindWindow": .bool(behind)]
                let steps = ["open", "opening", "appeared", "collapsing", "collapsed"]
                let images = try picturesFromSwift("glass-\(theme.isDark)-\(behind)")
                let reference = Dictionary(uniqueKeysWithValues: zip(steps, images))
                let view = try shown(openPage(document: LoomCompiler.compile(source), context: glassContext(theme), initialState: state, frame: CGRect(x: 0, y: 0, width: 340, height: 60), trust: .app))
                let window = try XCTUnwrap(view.window)
                window.orderFrontRegardless()
                view.replaceTheme(theme)
                window.isOpaque = !behind
                window.backgroundColor = behind ? .clear : theme.isDark ? .black : .white
                func compare(_ step: String, after delay: Double = 0.05) throws {
                    view.updateNow()
                    RunLoop.main.run(until: Date(timeIntervalSinceNow: delay))
                    let image = try picture(view)
                    XCTAssertTrue(view.isLive)
                    let swift = try XCTUnwrap(reference[step])
                    XCTAssertLessThan(try differing(swift, image), 12, "\(step), dark \(theme.isDark), behindWindow \(behind)")
                }
                try compare("open")
                view.setFrameSize(CGSize(width: 340, height: 60 + LoomMenuPresenter.topPanelOverlap))
                XCTAssertTrue(view.handle("appearFrom", [.int(86), .int(60)]))
                view.set("size", .list([.int(300), .int(60)]))
                try compare("opening", after: 0.75)
                XCTAssertTrue(view.handle("finishOpening"))
                view.setFrameSize(CGSize(width: 300, height: 60))
                view.set("size", .list([.int(300), .int(60)]))
                try compare("appeared")
                XCTAssertTrue(view.handle("expand"))
                view.set("collapseMs", .int(20))
                try compare("collapsing")
                view.set("collapseMs", .int(40))
                XCTAssertTrue(view.handle("change", [.string("collapseMs")]))
                try compare("collapsed")
                XCTAssertEqual(view.value(of: "bubble"), .bool(false))
                XCTAssertGreaterThan(try differing(images[2], images[4]), 80)
            }
        }
    }

    func testLiveGlassGroupMatchesSwiftDuringStretchAndMembershipChanges() throws {
        guard #available(macOS 26, *) else { throw XCTSkip("needs Liquid Glass") }
        func frames() throws -> [[CGRect]] {
            var snapshots: [[CGRect]] = []
            var groups: [NSGlassEffectContainerView] = []
            let context = glassContext(.light) { groups.append($0) }
            let view = try shown(openPage(document: LoomCompiler.compile(Self.fixture("rust-page-glass")), context: context, frame: CGRect(x: 0, y: 0, width: 240, height: 64), trust: .app))
            let root = try XCTUnwrap(view.layer)
            let group = try XCTUnwrap(groups.first { $0.layer?.isDescendant(of: root) == true }), parent = try XCTUnwrap(group.contentView)
            let first = try XCTUnwrap(parent.subviews.first)
            func capture(_ count: Int) throws {
                XCTAssertTrue(view.isLive)
                XCTAssertTrue(group.layer?.isDescendant(of: root) == true)
                XCTAssertEqual(group.spacing, 5)
                XCTAssertEqual(parent.subviews.count, count)
                XCTAssertTrue(parent.subviews.first === first && parent.subviews.allSatisfy { $0 is NSGlassEffectView && $0.superview === parent })
                let layer = try XCTUnwrap(group.layer)
                snapshots.append([layer.convert(layer.bounds, to: view.layer)] + parent.subviews.compactMap { $0.layer?.frame })
            }
            try capture(3)
            let clip = try XCTUnwrap(view.attachmentLayers(id: "clip").first)
            let pane = try XCTUnwrap(clip.rustGlassLayer ?? clip as? LoomLayer)
            XCTAssertTrue(pane.surface?.hostedGlass?.glass.view === first)
            XCTAssertTrue(first.superview === group.contentView)
            XCTAssertTrue(pane.surface?.hostedGlass?.group?.group.view === group)
            XCTAssertNotNil(view.pageRect(id: "clip"))

            let stretch = LoomGlassTouch.transform(size: first.frame.size, tracking: true, stretch: CGPoint(x: 16, y: 0))
            LoomPageLayers.pressPane(pane, first.frame, CATransform3DGetAffineTransform(stretch), 2, 0)
            try capture(3)
            XCTAssertNotEqual(snapshots[0], snapshots[1])
            LoomPageLayers.pressPane(pane, first.frame, .identity, 3, 0)
            for middle in [false, true] {
                view.publish("middle", .bool(middle)); view.updateNow()
                try capture(middle ? 3 : 2)
            }
            XCTAssertEqual(snapshots.first, snapshots.last)
            return snapshots
        }
        XCTAssertEqual(try frames(), try swiftDrawing("glass-frames"))
    }

    func testRustGlassPressTracksTheSelectedLayerUntilRelease() throws {
        hold(LoomAccessibilityDisplay.reduceMotion, { false }) { LoomAccessibilityDisplay.reduceMotion = $0 }
        let view = try hostedPage(Self.fixture("rust-page-glass-press"), configure: { $0.setFrameSize(CGSize(width: 80, height: 100)) }) { _, _ in EmptyControl() }
        view.window?.orderFrontRegardless()
        let point = try XCTUnwrap(view.pageRect(id: "hit")).origin
        let x = point.x + 4, y = point.y + 30, measures = view.text.layouts
        func press() -> CABasicAnimation? { view.attachmentLayers(id: "pane").flatMap(pieces).compactMap { $0.animation(forKey: LoomGlassTouch.key) as? CABasicAnimation }.first }
        for end in ["outside", "cancel", "escape", "reduced", "tap"] {
            view.reducedMotion = end == "reduced"
            try mouse(view, .leftMouseDown, x, y)
            view.updateNow()
            XCTAssertTrue(view.windowPress != nil && view.isLive, end)
            XCTAssertEqual(press()?.isRemovedOnCompletion == false, end != "reduced")
            switch end {
            case "outside":
                try mouse(view, .leftMouseDragged, x + 100, y)
                XCTAssertGreaterThan((press()?.toValue as? NSValue)?.caTransform3DValue.m41 ?? 0, 0)
            case "cancel": view.dropPress()
            case "escape": try key(view, 53)
            default: break
            }
            try mouse(view, .leftMouseUp, end == "outside" ? x + 100 : x, y)
            XCTAssertFalse(view.windowPress != nil || press()?.isRemovedOnCompletion == false, end)
            XCTAssertEqual(view.value(of: "taps"), .int(end == "tap" ? 2 : end == "reduced" ? 1 : 0), end)
            XCTAssertEqual(view.text.layouts, measures)
        }
        let voice = try XCTUnwrap(view.pageRect(id: "voice"))
        for count in 3...4 {
            try drag(view, from: CGPoint(x: voice.midX, y: voice.midY), to: CGPoint(x: voice.midX + 1, y: voice.midY))
            XCTAssertEqual(view.element(id: "voice")?.parent?.style.id, "voice.box")
            XCTAssertEqual(view.value(of: "taps"), .int(count))
        }
    }

    func testAPressMovesTheLayersTheRustPageShows() throws {
        hold(LoomAccessibilityDisplay.reduceMotion, { false }) { LoomAccessibilityDisplay.reduceMotion = $0 }
        let source = try Self.fixture("rust-page-press")
        let view = try shown(openPage(source, width: 200, height: 60, trust: .app))
        var now = Date().timeIntervalSince1970
        for (id, key) in [("glass", LoomGlassTouch.key), ("scale", "loom.pressScale"), ("dim", "loom.pressDim")] {
            let element = try XCTUnwrap(view.element(id: id)), frame = view.rect(of: element); XCTAssertTrue(view.isLive)
            func shown() -> [CALayer] {
                let layers = view.attachmentLayers(id: id)
                return id == "glass" ? layers.map { $0.rustGlassLayer ?? $0 } : layers
            }
            func check(_ down: Bool) {
                view.updateNow()
                if id == "glass" {
                    XCTAssertTrue(shown().allSatisfy { ($0.animation(forKey: key)?.isRemovedOnCompletion == false) == down }, id)
                    return
                }
                now += 0.4
                _ = view.display.advance(to: now)
                view.updateNow()
                let layers = shown()
                XCTAssertFalse(layers.isEmpty, id)
                for layer in layers {
                    XCTAssertEqual(layer.transform.m11, down && id == "scale" ? 0.9 : 1, accuracy: 0.0001, id)
                    XCTAssertEqual(layer.transform.m22, layer.transform.m11, id)
                    XCTAssertEqual(layer.opacity, down && id == "dim" ? 0.5 : 1, accuracy: 0.0001, id)
                }
            }
            XCTAssertEqual(frame, view.pageRect(id: id))
            XCTAssertFalse(shown().isEmpty, id)
            try mouse(view, .leftMouseDown, frame.midX + 4, frame.midY)
            check(true)
            try mouse(view, .leftMouseUp, frame.midX + 4, frame.midY)
            check(false)
            guard id == "glass" else { continue }
            send(.leftMouseDown, to: view, CGPoint(x: frame.midX, y: frame.midY), at: CACurrentMediaTime())
            XCTAssertTrue(shown().allSatisfy { $0.animation(forKey: key)?.isRemovedOnCompletion == false }, id)
            let target = (shown().first?.animation(forKey: key) as? CABasicAnimation)?.toValue as? NSValue
            XCTAssertGreaterThan(target?.caTransform3DValue.m11 ?? 0, 1)
            try mouse(view, .leftMouseUp, frame.midX, frame.midY)
        }
    }
}
#endif

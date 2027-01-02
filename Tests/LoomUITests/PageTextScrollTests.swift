import AppKit
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest
import LoomCoreAnimationCA


final class PageTextScrollTests: VisibleWindowTestCase {
    func testAScrollAfterSwiftsLayoutWokeEndsWhereItDoesWithoutThat() throws {
        let lists: [(name: String, words: (Int) -> Int)] = [("short", { _ in 1 }), ("tall", { _ in 160 }), ("short, then tall", { $0 < 60 ? 1 : 160 }), ("tall, then short", { $0 < 60 ? 160 : 1 })]
        let scrolls: [(name: String, scroll: (LoomMacPageView, Element) throws -> Void)] = [
            ("an update", { view, scroll in
                let y = try XCTUnwrap(view.shownScroll(in: scroll.style.id)).rest
                view.updateNow()
                XCTAssertEqual(scroll.scrollPosition, y, accuracy: 0.5)
            }),
            ("an offset", { $0.scroll($1, toOffset: 800, animated: false) }), ("the top", { $0.scroll($1, toOffset: 0, animated: false) }),
            ("the end", { $0.scroll($1, toOffset: $1.maxScrollOffset, animated: false) }), ("a step", { $0.scroll($1, by: -500) }),
            ("a page", { view, _ in
                view.keyDown(with: try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 1, windowNumber: view.window?.windowNumber ?? 0, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: true, keyCode: 116)))
            }),
        ]
        for (list, words) in lists {
            let items = Value.list((0 ..< 120).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: "word ", count: words($0)))]) })
            for (name, scrollIt) in scrolls {
                var ends: [(position: CGFloat, index: Int, place: CGFloat)] = []
                for wakes in [false, true] {
                    let view = try shown(openPage("state rows = []\nScrollView { List(spacing: 4) { for item in rows key item.id { Text(item.body).padding(8).fillWidth().id(\"r\\(item.id)\") } } }", width: 300, height: 240, state: ["rows": items], trust: .app))
                    view.window?.orderFrontRegardless()
                    let scroll = try XCTUnwrap(view.firstScroll()), what = "\(list), \(name), wakes \(wakes)"
                    view.scroll(scroll, toOffset: 3000, animated: false)
                    let before = scroll.scrollPosition, row = try XCTUnwrap(view.visibleRows().first, what)
                    if wakes {
                        XCTAssertNotNil(view.element(id: "r\(row.index)"), what)
                    }
                    XCTAssertEqual(scroll.scrollPosition, before, accuracy: 0.5, what)
                    try scrollIt(view, scroll)
                    view.updateNow()
                    let shown = try XCTUnwrap(view.visibleRows().first, what)
                    ends.append((scroll.scrollPosition, shown.index, shown.rect.minY))
                    if name == "the top" { XCTAssertEqual(scroll.scrollPosition, 0, accuracy: 0.5, what) }
                    if name == "the end" { XCTAssertGreaterThan(scroll.scrollPosition, before + 100, what) }
                    if name == "a page" { XCTAssertLessThan(scroll.scrollPosition, before - 100, what) }
                }
                XCTAssertEqual(ends[0].position, ends[1].position, accuracy: 0.5, "\(list), \(name)")
                XCTAssertEqual(ends[0].index, ends[1].index, "\(list), \(name)"); XCTAssertEqual(ends[0].place, ends[1].place, accuracy: 0.5, "\(list), \(name)")
            }
        }
    }

    func testAScrollOfOneListLeavesTheOtherInPlaceAfterSwiftsLayoutWoke() throws {
        let words = "lorem ipsum dolor sit amet consectetur ", names = ["left", "right"]
        let rows = Value.list((0 ..< 300).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: words, count: $0 * 7 % 5))]) })
        let lists = names.map { "ScrollView { List(spacing: 4) { for item in rows key item.id { Text(item.body).padding(8).fillWidth().id(\"\($0)\\(item.id)\") } } }.frame(width: 300, height: 360).id(\"\($0)\")" }
        var ends: [[CGFloat]] = []
        for wakes in [false, true] {
            let view = try shown(openPage("state rows = []\nstate n = 0\nVStack { Text(\"n \\(n)\"); HStack { \(lists.joined(separator: "; ")) } }", width: 600, height: 400, state: ["rows": rows], trust: .app))
            let scrolls = try names.map { try XCTUnwrap(view.element(id: $0)) }
            view.scroll(scrolls[0], toOffset: 3000, animated: false); view.scroll(scrolls[1], toOffset: 2000, animated: false)
            XCTAssertTrue(scrolls.allSatisfy { $0.scrollPosition > 1000 })

            if wakes { XCTAssertNotNil(view.element(id: "left\(try XCTUnwrap(view.visibleRows().first).index)")) }
            view.set("n", .int(1)); view.updateNow()
            view.scroll(scrolls[0], by: -100)
            ends.append(scrolls.map(\.scrollPosition))
        }
        for (list, name) in names.enumerated() { XCTAssertEqual(ends[0][list], ends[1][list], accuracy: 0.5, name) }
    }

    func testAScrollToAnOffsetShowsTheRowsOfSwiftAfterItsLayoutWoke() throws {
        let rows = Value.list((0 ..< 120).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: "word ", count: 1 + ($0 % 5) * 6))]) })
        let swiftRows: [(offset: CGFloat, index: Int)] = [(1600, 39), (2400, 55), (800, 17)]
        func positions(wakes: Bool) throws -> [(index: Int, place: CGFloat)] {
            let view = try shown(openPage("state rows = []\nScrollView { List(spacing: 4) { for item in rows key item.id { HStack { Text(item.body) }.padding(8).fillWidth().id(\"r\\(item.id)\") } } }", width: 300, height: 240, state: ["rows": rows], trust: .app))
            let scroll = try XCTUnwrap(view.firstScroll())
            return try swiftRows.map { offset, _ in
                view.scroll(scroll, toOffset: offset)
                let row = try XCTUnwrap(view.visibleRows().first)
                if wakes { XCTAssertNotNil(view.element(id: "r\(row.index)")) }
                return (row.index, row.rect.minY)
            }
        }
        let resting = try positions(wakes: false), woken = try positions(wakes: true)
        for (turn, swift) in swiftRows.enumerated() {
            XCTAssertEqual(woken[turn].index, resting[turn].index, "\(swift.offset)"); XCTAssertEqual(woken[turn].place, resting[turn].place, accuracy: 0.5, "\(swift.offset)")
            XCTAssertLessThanOrEqual(abs(woken[turn].index - swift.index), 2, "\(swift.offset): \(woken[turn])")
        }
    }

    private func scrollByHand(_ view: LoomMacPageView, _ dy: Int32, times: Int, at point: CGPoint = CGPoint(x: 100, y: 200)) throws {
        try sendWheel(view, 0, phase: 1, at: point)
        for _ in 0 ..< times { try sendWheel(view, dy, phase: 2, at: point) }
        try sendWheel(view, 0, phase: 4, at: point)
        view.stopScroll(in: "")
    }

    private func moveMouse(_ view: LoomMacPageView) throws {
        view.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: CGPoint(x: 100, y: 200), modifierFlags: [], timestamp: 1,
                                                               windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 1, clickCount: 0, pressure: 0)))
        view.updateNow()
    }

    func testAListScrolledByHandStaysInPlaceAfterTheMouseMoved() throws {
        let words = "lorem ipsum dolor sit amet consectetur ", count = 300
        let rows = Value.list((0 ..< count).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: words, count: $0 * 7 % 5))]) })
        let changes: [(name: String, moved: CGFloat, change: (LoomMacPageView) throws -> Void)] = [
            ("a value", 0, { $0.set("n", .int(1)); $0.updateNow() }),
            ("one row", 0, { _ = $0.runtime.applyListOps("rows", [.patch(key: .int(5), fields: ["body": .string("changed 5")], at: 5)]); $0.updateNow() }),
            ("wheel", 20, { try self.scrollByHand($0, -10, times: 2) }),
            ("host listens", 0, { $0.followScrolls {}; $0.set("n", .int(1)); $0.updateNow() }),
            ("host stops", 0, { view in
                let cancel = view.followScrolls {}
                view.set("n", .int(1))

                view.updateNow()
                cancel()
                view.set("n", .int(2))
                view.updateNow()
            })
        ]
        for (anchor, dy) in [("", Int32(-100)), ("anchor: .bottom", 100)] {
            let source = "state rows = []\nstate n = 0\nVStack { Text(\"n \\(n)\"); ScrollView\(anchor.isEmpty ? "" : "(\(anchor))") { List(spacing: 4) { for item in rows key item.id { Text(item.body).font(.body).padding(8).fillWidth().id(\"r\\(item.id)\") } } }.id(\"list\").fillWidth().fillHeight() }.fillHeight()"
            for test in changes {
                let view = try shown(openPage(source, width: 420, height: 400, state: ["rows": rows], trust: .app))
                let name = "\(anchor) \(test.name)", opened = try XCTUnwrap(view.visibleRows().first)
                XCTAssertNotNil(view.element(id: "list"), name)
                try scrollByHand(view, dy, times: 30)
                try moveMouse(view)
                let before = try XCTUnwrap(view.visibleRows().first)
                XCTAssertGreaterThan(abs(before.index - opened.index), 20, name)
                try test.change(view)
                let after = try XCTUnwrap(view.visibleRows().first)
                if test.moved == 0 {
                    XCTAssertEqual(before.index, after.index, name)
                    XCTAssertEqual(before.rect.minY, after.rect.minY, accuracy: 1, name)
                } else {
                    XCTAssertLessThanOrEqual(after.index - before.index, 1, name)
                    XCTAssertGreaterThanOrEqual(after.index, before.index, name)
                    if after.index == before.index { XCTAssertEqual(before.rect.minY - after.rect.minY, test.moved, accuracy: 1, name) }
                }
            }
        }
    }

    func testAListScrolledByHandStaysInPlaceWhenTheTextSizeChanges() throws {
        let words = "lorem ipsum dolor sit amet consectetur ", count = 300
        let rows = Value.list((0 ..< count).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: words, count: $0 * 7 % 5))]) })
        let source = "state rows = []\nScrollView { List(spacing: 4) { for item in rows key item.id { Text(item.body).font(.body).padding(8).fillWidth().id(\"r\\(item.id)\") } } }.id(\"list\")"
        for isMouseMoved in [false, true] {
            let view = try shown(openPage(source, width: 420, height: 400, state: ["rows": rows], trust: .app))
            try scrollByHand(view, -100, times: 30)
            if isMouseMoved { try moveMouse(view) }
            let before = try XCTUnwrap(view.visibleRows().first), theme = view.theme
            XCTAssertGreaterThan(before.index, 20, "mouse \(isMouseMoved)")
            view.replaceTheme(LoomTheme(colors: theme.colors, fontSizes: theme.fontSizes.mapValues { ($0.0 + 4, $0.1) }, isDark: theme.isDark))
            view.updateNow()
            XCTAssertLessThanOrEqual(abs(try XCTUnwrap(view.visibleRows().first).index - before.index), 1, "mouse \(isMouseMoved)")
        }
    }

    func testAListStaysAtTheRevealedRowWhenAValueChanges() throws {
        let words = "lorem ipsum dolor sit amet consectetur ", count = 300
        let rows = Value.list((0 ..< count).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: words, count: $0 * 7 % 5))]) })
        for anchor in ["", "(anchor: .bottom)"] {
            let source = "state rows = []\nstate n = 0\nVStack { Text(\"n \\(n)\"); ScrollView\(anchor) { List(spacing: 4) { for item in rows key item.id { Text(item.body).font(.body).padding(8).fillWidth().id(\"r\\(item.id)\") } } }.fillWidth().fillHeight() }.fillHeight()"
            let view = try shown(openPage(source, width: 420, height: 400, state: ["rows": rows], trust: .app))
            for (turn, target) in [150, 260, 42].enumerated() {
                let name = "\(anchor) \(target)"
                XCTAssertTrue(view.reveal(id: "r\(target)", animated: false, flash: false), name)
                let before = try XCTUnwrap(view.visibleRows().first)
                XCTAssertTrue((target - 15 ... target).contains(before.index), "\(name): \(before)")
                view.set("n", .int(turn + 1)); view.updateNow()
                let after = try XCTUnwrap(view.visibleRows().first)
                XCTAssertEqual(before.index, after.index, name)
                XCTAssertEqual(before.rect.minY, after.rect.minY, accuracy: 1, name)
            }
        }
    }

    #if DEBUG
    func testRevealByIdLandsRustOnSameRowAsSwift() throws {
        let source = "state messages = []\nScrollView(anchor: .bottom) { List(spacing: 4) { for m in messages key m.id { VStack { Text(m.body) }.padding(8).fillWidth().id(\"m\\(m.id)\") } } }"
        let messages = Value.list((1 ... 300).map { .record(["id": .int($0), "body": .string("msg \($0) " + String(repeating: "lorem ipsum ", count: 1 + ($0 * 7 % 11)))]) })
        let rustView = try shown(openPage(source, width: 340, height: 360, state: ["messages": messages], trust: .app))
        XCTAssertEqual(rustView.isLive, true)
        for target in [15, 150, 260, 42] {
            let id = "m\(target)"
            let swift: [CGFloat] = try swiftDrawing("reveal-\(target)")
            XCTAssertTrue(rustView.reveal(id: id, animated: false, flash: false))
            XCTAssertEqual(rustView.rect(of: try XCTUnwrap(rustView.element(id: id))).minY, swift[0], accuracy: 2.0, "target \(id) Y mismatch")
            let rustFirst = try XCTUnwrap(rustView.visibleRows().first)
            XCTAssertEqual(rustFirst.index, Int(swift[1]))
            XCTAssertEqual(rustFirst.rect.minY, swift[2], accuracy: 2.0, "first visible row mismatch after reveal(\(id))")
        }
        let changes: [LoomListOp] = [.move(key: .int(200), to: 4, from: 199), .patch(key: .int(1), fields: ["body": .string("edited")], at: 0), .remove(key: .int(300), at: 299)]
        XCTAssertEqual(rustView.value(of: "messages"), messages)
        XCTAssertTrue(rustView.runtime.applyListOps("messages", changes))
        var expected = try XCTUnwrap(messages.asList)
        expected.insert(expected.remove(at: 199), at: 4)
        expected[0] = .record(["id": .int(1), "body": .string("edited")])
        expected.removeLast()
        XCTAssertEqual(rustView.value(of: "messages"), .list(expected))
        XCTAssertEqual(rustView.listCount(of: "messages"), 299)
    }
    #endif

    func testAScrolledListKeepsItsPlaceWhenThePageChangesItsSize() throws {
        let words = "lorem ipsum dolor sit amet consectetur ", count = 600
        let rows = Value.list((0 ..< count).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: words, count: $0 * 7 % 5))]) })
        let list = "List(spacing: 4) { for item in rows key item.id { Text(item.body).font(.body).padding(8).fillWidth().id(\"r\\(item.id)\") } }"
        let page = "state rows = []\nScrollView { \(list) }.id(\"list\")", bottom = "state rows = []\nScrollView(anchor: .bottom) { \(list) }.id(\"list\")"
        let sheet = "state rows = []\nstate open = true\nZStack(alignment: .topLeading) { Rect().fill(\"#336699\"); if open { VStack { Text(\"Sheet\"); ScrollView { \(list) }.id(\"list\").fillWidth().fillHeight() }.fillWidth().fillHeight() } }"
        func size(_ width: CGFloat, _ height: CGFloat) -> (LoomMacPageView) -> Void { { $0.setFrameSize(NSSize(width: width, height: height)) } }
        let cases: [(name: String, source: String, change: (LoomMacPageView) -> Void)] = [
            ("lower", page, size(420, 300)), ("higher", page, size(420, 520)), ("narrower", page, size(260, 400)), ("wider", page, size(580, 400)),
            ("smaller", page, size(260, 300)), ("history", bottom, size(260, 400)), ("sheet", sheet, size(420, 300)), ("sheet, narrower", sheet, size(260, 400))
        ]
        for test in cases {
            let view = try shown(openPage(test.source, width: 420, height: 400, state: ["rows": rows], trust: .app))
            let list = try XCTUnwrap(view.firstScroll())
            for offset in stride(from: 1000, through: 9000, by: 2000) { view.scroll(list, toOffset: CGFloat(offset), animated: false) }
            let before = try XCTUnwrap(view.visibleRows().first), measures = view.text.layouts
            test.change(view); view.updateNow(); XCTAssertEqual(view.text.layouts, measures, test.name)
            let after = try XCTUnwrap(view.visibleRows().first)
            XCTAssertLessThanOrEqual(abs(before.index - after.index), 1, "\(test.name)")
            XCTAssertGreaterThan(list.scrollPosition, 4000, "\(test.name)")
        }
    }

    private func sendWheel(_ view: LoomMacPageView, _ dy: Int32, dx: Int32 = 0, phase: Int64, at point: CGPoint = CGPoint(x: 100, y: 120)) throws {
        view.scrollWheel(with: wheel(dy: dy, dx: dx, phase: phase), at: point)
    }
}

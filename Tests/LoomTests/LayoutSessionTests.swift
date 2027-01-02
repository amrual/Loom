import LoomCompiler
@testable import LoomCore
import XCTest

final class LayoutSessionTests: XCTestCase {
    func testDocumentStateAndViewportDriveTheLiveTree() throws {
        let document = try LoomCompiler.compile("""
        state title = ""
        VStack(spacing: 4) {
            Text(title).font(size: 18)
            Image("avatar")
            Text(spans: [["text": "Hi "], ["text": "👋", "weight": "bold"]])
            Text("**link** [here](open)").markdown()
        }
        """)
        let session = LoomLayoutSession(document: document, state: ["title": .string("One")], measurer: FixedMeasurer())
        let root = session.layout(in: CGSize(width: 240, height: 200))
        let reads = session.runtime.stats.treeReads
        XCTAssertTrue(session.runtime.adoptFrames(session.runtime))
        XCTAssertTrue(session.runtime.adoptFrames(session.runtime, placed: true))
        XCTAssertEqual(session.runtime.stats.treeReads, reads)
        let children = root.layoutChildren
        XCTAssertEqual(children.count, 4)
        let title = try XCTUnwrap(children.first)
        XCTAssertEqual(title.textRuns.string, "One")
        XCTAssertEqual(title.effectiveFont.size, 18)
        XCTAssertEqual(title.frame.size, CGSize(width: 21, height: 16))
        let image = try XCTUnwrap(children.first { $0.kind == .image })
        XCTAssertEqual(image.style.image, "avatar")
        XCTAssertEqual(image.frame.minY, title.frame.maxY + 4)
        XCTAssertEqual(image.frame.size, CGSize(width: 20, height: 20))
        let rich = try XCTUnwrap(children.first { $0.textRuns.string == "Hi 👋" })
        XCTAssertEqual(rich.textRuns.rich.runs.last?.weight, "bold")
        XCTAssertEqual(rich.textRuns.rich.runs.last?.range, NSRange(location: 3, length: 2))
        XCTAssertEqual(children.last?.textRuns.string, "link here")
        XCTAssertEqual(children.last?.textRuns.rich.links.first?.target, "open")

        session.runtime.set("title", .string("Changed"))
        let resized = session.layout(in: CGSize(width: 180, height: 300))
        XCTAssertTrue(root === resized)
        XCTAssertEqual(resized.frame.size, CGSize(width: 180, height: 300))
        XCTAssertEqual(title.textRuns.string, "Changed")
        XCTAssertEqual(title.frame.width, 49)
    }

    func testAnAnimatedUpdateIsAnnouncedBeforeItsChangesAndHandedOnWithItsCurve() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state on = false
        state seen = 0
        on slide() { on = false; withAnimation(0.25) { withAnimation(0.5) { on = true } } }
        on jump() { on = false }
        on idle() { withAnimation(1) { on = on } }
        on open() { on = true }
        VStack { Rect().frame(width: on ? 80 : 40, height: 10 + seen).onChange(of: seen) { withAnimation(0.3) { on = !on } } }
        """), measurer: FixedMeasurer())
        var widths: [CGFloat?] = [], curves: [LoomCurve] = []
        session.runtime.willChange = { widths.append($0.style.width) }
        func layout() {
            session.moveCurve = nil
            _ = session.layout(in: CGSize(width: 200, height: 200))
            if let curve = session.moveCurve { curves.append(curve) }
        }
        func run(_ action: String) {
            XCTAssertTrue(session.runtime.handle(action, []))
            layout()
        }
        _ = session.layout(in: CGSize(width: 200, height: 200))
        for action in ["jump", "open", "jump"] { run(action) }
        XCTAssertEqual(widths, [])
        run("slide")
        XCTAssertEqual(widths, [40])
        XCTAssertEqual(curves, [LoomCurve(kind: .timing("easeOut"), duration: 0.5, delay: 0)])
        run("idle")
        XCTAssertEqual(curves.count, 1)
        widths = []
        session.runtime.set("seen", .int(1))
        layout()
        XCTAssertEqual(widths, [80])
        XCTAssertEqual(curves.last?.duration, 0.3)
        let spring = LoomCurve.spring(response: 0.4, bounce: 0.2)
        session.runtime.animateNextFlush(0.7, curve: spring)
        run("open")
        XCTAssertEqual(curves.last?.kind, spring.kind)
        XCTAssertEqual(curves.last?.duration, 0.7)
    }

    func testAStructuralUpdateIsHandedOnWithItsCurve() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        meta structuralAnimation = 0.2
        state items = [1, 2, 3]
        state wide = false
        state tint = "#ff0000"
        VStack(spacing: 0, alignment: .leading) {
            Rect().fill(tint).frame(width: wide ? 80 : 40, height: 10)
            List(spacing: 0) { for item in items key item { Rect().frame(height: 20).fillWidth().id("\\(item)") } }
        }
        """), measurer: FixedMeasurer(), visibleRowsOnly: true)
        func change(_ slot: String, _ value: Value) -> LoomCurve? {
            session.moveCurve = nil
            session.runtime.set(slot, value)
            _ = session.layout(in: CGSize(width: 200, height: 400))
            return session.moveCurve
        }
        _ = session.layout(in: CGSize(width: 200, height: 400))
        session.moveCurve = nil
        _ = session.layout(in: CGSize(width: 300, height: 400))
        XCTAssertNil(session.moveCurve)
        XCTAssertNil(change("tint", .string("#0000ff")))
        XCTAssertNil(change("wide", .bool(true)))
        let added = try XCTUnwrap(change("items", .list([.int(9), .int(1), .int(2), .int(3)])))
        XCTAssertEqual(added, LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0))
        XCTAssertNotNil(change("items", .list([.int(9), .int(1), .int(2)])))
        session.runtime.animateNextFlush(0.5)
        let asked = try XCTUnwrap(change("wide", .bool(false)))
        XCTAssertEqual(asked.duration, 0.5)
        session.structuralAnimation = 0
        XCTAssertNil(change("items", .list([.int(1)])))
    }

    func testTheCurveOfAnAnimatedUpdateStaysUntilItIsTaken() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        meta structuralAnimation = 0.2
        state items = [1, 2]
        state wide = false
        VStack(spacing: 0) { for item in items key item { Rect().frame(width: wide ? 80 : 40, height: 10) } }
        """), measurer: FixedMeasurer()), size = CGSize(width: 200, height: 200)
        func curve(_ slot: String, _ value: Value, _ asked: LoomCurve? = nil) -> LoomCurve? {
            session.moveCurve = nil
            if let asked { session.runtime.animateNextFlush(asked.duration, curve: asked) }
            session.runtime.set(slot, value)
            _ = session.layout(in: size)
            return session.moveCurve
        }
        _ = session.layout(in: size)
        XCTAssertNil(curve("wide", .bool(true)))
        XCTAssertEqual(curve("items", .list([.int(3), .int(1), .int(2)])), LoomCurve(kind: .timing("easeOut"), duration: 0.2, delay: 0))
        let spring = LoomCurve.spring(response: 0.4, bounce: 0.2)
        XCTAssertEqual(curve("wide", .bool(false), spring), spring)
        _ = session.layout(in: size)
        XCTAssertEqual(session.moveCurve, spring)
    }

    func testAListKnowsWhichOfItsRowsAreShown() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state hidden = false
        ScrollView { VStack(spacing: 0) { Rect().frame(height: 40); List(spacing: 0) { for item in range(400) key item { Rect().frame(height: 20).fillWidth() } }.hidden(hidden); List(spacing: 0) { for item in range(3) key item { Rect().frame(height: 20).fillWidth() } } } }.fillWidth().fillHeight()
        """), measurer: FixedMeasurer(), visibleRowsOnly: true)
        let size = CGSize(width: 200, height: 100), scroll = try first(.scroll, session.layout(in: size))
        func shown() -> [Range<Int>] { session.runtime.lazyForEaches.map(\.renderedRange) }
        XCTAssertEqual(shown(), [0..<3, 0..<0])
        scroll.scrollOffset.y = 1_050
        _ = session.layout(in: size)
        XCTAssertEqual(shown(), [50..<56, 0..<0])
        scroll.scrollOffset.y = 8_000
        _ = session.layout(in: size)
        XCTAssertEqual(shown(), [398..<400, 0..<3])
        session.runtime.set("hidden", .bool(true))
        _ = session.layout(in: size)
        XCTAssertEqual(shown().first, 0..<0)
    }

    func testOnlyAnUpdateOfTheRowsIsAChangeOfAList() throws {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("""
        state count = 400
        state shift = 0
        ScrollView { VStack(spacing: 0) { Rect().frame(height: 10 + shift); List(spacing: 0) { for item in range(count) key item { Rect().frame(height: 20).fillWidth() } } } }.fillWidth().fillHeight()
        """), measurer: FixedMeasurer(), visibleRowsOnly: true)
        let size = CGSize(width: 200, height: 200), root = session.layout(in: size)
        XCTAssertFalse(session.listsChanged)
        session.followsLists = true
        root.layoutChildren.first?.scrollOffset.y = 4000
        session.runtime.set("shift", .int(5))
        _ = session.layout(in: size)
        XCTAssertFalse(session.listsChanged)
        session.runtime.set("count", .int(390))
        _ = session.layout(in: size)
        XCTAssertTrue(session.listsChanged)
    }

    func testLayoutBuildsTheRevealedColumnOutsideThePreviousWindow() throws {
        let session = try makeSession(#"""
        state tab = 80
        ScrollView(.horizontal, reveal: "tab \(tab)") {
            List(.horizontal, spacing: 0) {
                for i in range(100) key i { Rect().frame(width: 60, height: 20).id("tab \(i)") }
            }
        }.frame(height: 40).fillWidth()
        """#, [:])
        for tab in [80, 3, 95] {
            session.runtime.set("tab", .int(tab))
            let root = session.layout(in: CGSize(width: 200, height: 40))
            let scroll = try first(.hscroll, root)
            let rows = try XCTUnwrap(session.runtime.lazyForEaches.first)
            XCTAssertTrue(rows.isLazyRowRealized(tab))
            XCTAssertLessThan(rows.children.count, 100)
            XCTAssertGreaterThanOrEqual(scroll.scrollOffset.x, CGFloat(tab * 60 - 140) - 0.01)
            XCTAssertLessThanOrEqual(scroll.scrollOffset.x, CGFloat(tab * 60) + 0.01)
        }
    }

    func testSizeIsTheHeightOfTheDocumentAtAWidth() throws {
        let document = try LoomCompiler.compile("""
        state rows = 1
        VStack(spacing: 0) { for i in range(rows) { Rect().fillWidth().frame(height: 40) } }.fillWidth()
        """)
        let session = LoomLayoutSession(document: document, measurer: FixedMeasurer())
        XCTAssertEqual(session.size(maxWidth: 120), CGSize(width: 120, height: 40))
        session.runtime.set("rows", .int(3))
        XCTAssertEqual(session.size(maxWidth: 120), CGSize(width: 120, height: 120))
        XCTAssertEqual(session.size(maxWidth: .infinity), CGSize(width: 10_000, height: 120))
        let root = session.layout(in: CGSize(width: 60, height: 50))
        XCTAssertEqual(root.frame.size, CGSize(width: 60, height: 50))
        XCTAssertEqual(session.size(maxWidth: 60), CGSize(width: 60, height: 120))
    }

    func testAMeasuredUpdateReportsItsOwnDuration() throws {
        let document = try LoomCompiler.compile("state on = false\nVStack(spacing: 0) { if on { Rect().frame(height: 20) } }")
        let session = LoomLayoutSession(document: document, measurer: FixedMeasurer())
        _ = session.layout(in: CGSize(width: 100, height: 100))
        var durations: [Double] = []
        session.flushed = { durations.append($1) }
        session.runtime.animateNextFlush(0.3)
        session.runtime.set("on", .bool(true))
        _ = session.layout(in: CGSize(width: 100, height: 100))
        session.runtime.set("on", .bool(false))
        _ = session.size(maxWidth: 100)
        XCTAssertEqual(durations, [0.3, 0])
    }

    func testSizeCountsLazyRowsByTheFirstRow() throws {
        let document = try LoomCompiler.compile("""
        List(spacing: 0) { for i in range(5000) key i { Rect().fillWidth().frame(height: 100) } }.fillWidth()
        """)
        let session = LoomLayoutSession(document: document, measurer: FixedMeasurer(), visibleRowsOnly: true)
        XCTAssertEqual(session.size(maxWidth: 70), CGSize(width: 70, height: 500_000))
        XCTAssertEqual(session.runtime.lazyForEaches.first?.children.count, 1)
    }

    func testHostMeasuresDocumentExpressionsBeforeInitialLayout() throws {
        final class Host: TextMeasurer, LoomSpanTextLayout {
            func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { .zero }
            func imageSize(_ element: Element) -> CGSize { .zero }
            func loomSpanTextSize(_ spans: Value, style: Style, maxWidth: CGFloat, lineLimit: Int?) -> (size: CGSize, lines: Int)? {
                XCTAssertEqual(LoomSpans.plainText(spans), "ab")
                XCTAssertEqual(style.font.size, 17)
                XCTAssertEqual(maxWidth, 81)
                XCTAssertEqual(lineLimit, 2)
                return (CGSize(width: 15.5, height: 24), 1)
            }
        }
        let doc = try LoomCompiler.compile("""
        import text
        VStack {
            Text(str(text.measure("ab", 17, 81, 2)[0]))
            Text(str(text.size([["text": "ab"]], ["size": 17], 81, 2)[0]))
            Text(str(text.measure("", 17)[2]))
        }
        """, libraries: .standard)
        let session = LoomLayoutSession(document: doc, measurer: Host())
        let root = session.layout(in: CGSize(width: 200, height: 80))
        XCTAssertEqual(root.layoutChildren.map { $0.style.text }, ["16", "15.5", "0"])
    }

    private static let chat = """
    state messages = []
    ScrollView { List(spacing: 2) { for m in messages key m.id { Text(m.text).id(str(m.id)) } } }.id("chat")
    """

    private static func messages(_ count: Int) -> [Value] {
        (0..<count).map { .record(LoomRecord(["id": .int($0), "text": .string(String(repeating: "word ", count: 1 + $0 * 7 % 23))])) }
    }

    private func makeSession(_ source: String, _ state: [String: Value], visibleRowsOnly: Bool = true) throws -> LoomLayoutSession {
        LoomLayoutSession(document: try LoomCompiler.compile(source), state: state, measurer: FixedMeasurer(), visibleRowsOnly: visibleRowsOnly)
    }

    private func first(_ kind: NodeKind, _ root: Element) throws -> Element {
        var found = root.kind == kind ? root : nil
        root.forEachDescendant { if found == nil, $0.kind == kind { found = $0 } }
        return try XCTUnwrap(found)
    }

    private func visibleRows(_ scroll: Element) -> [String: CGRect] {
        var rows: [String: CGRect] = [:]
        scroll.forEachDescendant { text in
            guard text.kind == .text, let list = text.layoutParent else { return }
            let frame = text.frame.offsetBy(dx: list.frame.minX - scroll.scrollOffset.x, dy: list.frame.minY - scroll.scrollOffset.y)
            if frame.intersects(CGRect(origin: .zero, size: scroll.frame.size)) { rows[text.style.id] = frame }
        }
        return rows
    }

    func testKeptElementsOutliveTheirVisibility() throws {
        let size = CGSize(width: 200, height: 400)
        let session = try makeSession(Self.chat, ["messages": .list(Self.messages(2_000))])
        let scroll = try first(.scroll, session.layout(in: size))
        let kept = try first(.text, scroll)
        weak var dropped = try XCTUnwrap(session.runtime.lazyForEaches.first).children[1]
        session.keptElements = [kept]
        scroll.scrollOffset.y = 30_000
        for _ in 0..<3 { _ = session.layout(in: size) }
        XCTAssertNotNil(kept.parent)
        XCTAssertNotEqual(dropped?.locals.last, .int(1))
        session.keptElements = []
        for _ in 0..<3 { _ = session.layout(in: size) }
        XCTAssertNil(session.runtime.lazyForEaches.first?.lazyRows?[0])
        session.runtime.set("messages", .list([]))
        _ = session.layout(in: size)
        XCTAssertNil(dropped)
    }

    func testRealizedGridOrderAfterReverseScrollAndMovesWithAHeldCell() throws {
        let session = try makeSession("""
        state photos = []
        ScrollView { LazyGrid(columns: 5, spacing: 0, cellHeight: 40) {
            for p in photos key p.id { Text(str(p.id)).frame(height: 40).id(str(p.id)) }
        } }
        """, ["photos": .list(Self.messages(2_000))])
        let scroll = try first(.scroll, session.layout(in: Self.chatSize))
        let grid = try XCTUnwrap(session.runtime.lazyForEaches.first)
        let held = try XCTUnwrap(grid.children.first)
        session.keptElements = [held]
        func checkOrder(_ offset: CGFloat) throws {
            scroll.scrollOffset.y = offset
            _ = session.layout(in: Self.chatSize)
            let realized = try XCTUnwrap(grid.lazyRows).compactMap { $0 }
            XCTAssertEqual(grid.children.map(ObjectIdentifier.init), realized.map(ObjectIdentifier.init))
        }
        try checkOrder(8_000)
        XCTAssertTrue(grid.children.first === held)
        XCTAssertLessThan(grid.children.count, 300)
        try checkOrder(7_200)
        session.keptElements = []
        try checkOrder(0)
        XCTAssertTrue(session.runtime.applyListOps("photos", [.move(key: .int(1), to: 8, from: 1)]))
        try checkOrder(0)
        XCTAssertEqual(grid.children[8].key, .int(1))
    }

    func testAllRowsOfAMatchingListAreBuiltOnRequest() throws {
        let source = """
        state value = ""
        ScrollView { List(spacing: 0) { for i in range(400) key i { if i == 300 { TextField(text: $value) } else { Text("row") } } } }
        """
        let session = try makeSession(source, [:])
        _ = session.layout(in: CGSize(width: 200, height: 400))
        let rows = try XCTUnwrap(session.runtime.lazyForEaches.first)
        XCTAssertLessThan(rows.children.count, 120)
        session.realizeFieldRows()
        XCTAssertEqual(rows.children.compactMap { $0.locals.last?.asInt }, Array(0..<400))
        let plain = try makeSession(source.replacingOccurrences(of: "TextField(text: $value)", with: "Slider($value)").replacingOccurrences(of: "\"\"", with: "0"), [:])
        _ = plain.layout(in: CGSize(width: 200, height: 400))
        plain.realizeFieldRows()
        XCTAssertLessThan(try XCTUnwrap(plain.runtime.lazyForEaches.first).children.count, 120)
    }

    func testAViewThatTurnsInPlaceKeepsItsFrame() throws {
        let session = try makeSession("""
        state turned = false
        state shown = true
        ZStack {
            ZStack { if shown { Rect().frame(width: 50, height: 40).offset(x: 70) } }.layoutDirection(turned ? .leftToRight : .rightToLeft)
        }
        """, [:])
        session.engine.rightToLeft = true
        let size = CGSize(width: 200, height: 100), root = session.layout(in: size), rect = try first(.rect, root), frame = rect.frame
        session.runtime.set("turned", .bool(true))
        _ = session.layout(in: size)
        XCTAssertEqual(rect.frame, frame)
        XCTAssertEqual(rect.style.offsetX, 70)
    }

    func testOnlyRowsWithANewLetterAreMeasuredAgainAndAllStayInTheirPlaceWhenAFontArrives() throws {
        final class Measurer: TextMeasurer, LoomSpanTextLayout {
            var height: CGFloat = 20, asked: Set<String> = [], isAnswerOutdated = true
            func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
                asked.insert(element.style.text)
                return CGSize(width: 10, height: height)
            }
            func loomSpanTextSize(_ spans: Value, style: Style, maxWidth: CGFloat, lineLimit: Int?) -> (size: CGSize, lines: Int)? {
                asked.insert(LoomSpans.plainText(spans))
                return (CGSize(width: height, height: height), 1)
            }
            func imageSize(_ element: Element) -> CGSize { .zero }
            func isOutdated(_ element: Element) -> Bool { element.style.text.hasSuffix("0") }
            func forgetShapes() -> Bool {
                (height, asked) = (height + 10, [])
                return isAnswerOutdated
            }
        }
        let document = try LoomCompiler.compile("""
        import text
        func room(name) = text.measure(name, 13)[0]
        ZStack {
            ScrollView { List(spacing: 0) { for i in range(600) key i { Text(str(i)).id(str(i)) } } }
            Rect().frame(width: room("title0"), height: 5).id("title")
        }
        """)
        let measurer = Measurer(), session = LoomLayoutSession(document: document, measurer: measurer, visibleRowsOnly: true), scroll = try scrolled(session, to: 6_010)
        let before = visibleRows(scroll)
        LoomTextShapers.reset()
        for _ in 0..<2 { _ = session.layout(in: Self.chatSize) }
        XCTAssertEqual(visibleRows(scroll)["300"], before["300"].map { CGRect(x: 0, y: $0.minY, width: $0.width, height: 30) })
        XCTAssertEqual(visibleRows(scroll)["301"], before["301"]?.offsetBy(dx: 0, dy: 10))
        XCTAssertEqual(session.runtime.root.descendant(id: "title")?.frame.width, 30)
        XCTAssertTrue(measurer.asked.contains("300") && measurer.asked.allSatisfy { $0.hasSuffix("0") })
        measurer.isAnswerOutdated = false
        LoomTextShapers.reset()
        _ = session.layout(in: Self.chatSize)
        XCTAssertFalse(measurer.asked.contains("title0"))
    }

    private static let chatSize = CGSize(width: 200, height: 400)

    private func scrolled(_ session: LoomLayoutSession, to offset: CGFloat = 5_000) throws -> Element {
        let scroll = try first(.scroll, session.layout(in: Self.chatSize))
        scroll.scrollOffset.y = offset
        scroll.sticksToBottom = false
        for _ in 0..<2 { _ = session.layout(in: Self.chatSize) }
        return scroll
    }
}

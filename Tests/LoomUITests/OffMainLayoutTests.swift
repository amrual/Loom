import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class OffMainLayoutTests: XCTestCase {
    static let messages = [
        "Short one",
        "A message that is long enough to wrap onto a second line in a narrow column of a chat list",
        "Hi",
        "This is a much longer message that keeps going and going so that it wraps over three or even four lines when the list is about four hundred points wide, which is typical",
        "Meeting at 5?",
        "Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua. Ut enim ad minim veniam, quis nostrud exercitation ullamco laboris nisi ut aliquip ex ea commodo consequat.",
        "ok",
    ]

    static var chatList: String {
        let list = messages.map { "\"\($0)\"" }.joined(separator: ", ")
        return """
        state count = 10000
        state messages = [\(list)]
        ScrollView {
            List {
                for i in range(count) {
                    HStack(spacing: 10, alignment: .top) {
                        Circle().frame(width: 36, height: 36).fill(.accent)
                        VStack(spacing: 2, alignment: .leading) {
                            HStack { Text("Sender number \\(i)").font(.headline); Spacer(); Text("12:\\(i % 60)").color(.secondary) }
                            Text("\\(messages[i % 7]) #\\(i)")
                        }
                    }.padding(h: 14, v: 7)
                }
            }
        }
        """
    }

    func makeChat() throws -> LoomMacPageView {
        return try rendered(Self.chatList, width: 420, height: 720, encoded: true)
    }

    func settle(_ view: LoomMacPageView) {
        for _ in 0..<12 {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002))
        }
    }

    func rowFrames(_ view: LoomMacPageView) -> [Int: CGFloat] {
        let scroll = view.firstScroll()!
        let visible = CGRect(origin: scroll.scrollOffset, size: scroll.frame.size)
        var out: [Int: CGFloat] = [:]
        func visit(_ e: Element) {
            if e.kind == .hstack, e.layoutParent?.kind == .list, e.frame.intersects(visible), let row = e.parent?.locals.last?.asInt {
                out[row] = e.frame.minY - scroll.scrollOffset.y
            }
            e.children.forEach(visit)
        }
        visit(view.tree)
        return out
    }

    func lazyRows(_ view: LoomMacPageView) -> Element {
        var found: Element?
        view.tree.forEachDescendant { if $0.isLazy { found = $0 } }
        return found!
    }

    func testRowsWarmOnlyTheTextOfTheirOwnBranch() throws {
        func warmed(_ row: String) throws -> Int {
            let source = """
            state count = 1000
            ScrollView {
                List(spacing: 0) {
                    for i in range(count) {
                        HStack { \(row) }.frame(height: 40).fillWidth()
                    }
                }
            }
            """
            let view = try openPage(source, width: 320, height: 400, encoded: true)
            view.text.sharedBoxes = nil
            view.updateNow()
            settle(view)
            return view.text.warmed
        }
        let plain = try warmed("Text(\"Person \\(i)\")")
        let mixed = try warmed("if i % 2 == 0 { Text(\"Person \\(i)\") } else { Text(\"Message \\(i)\") }")
        XCTAssertGreaterThan(mixed, 0)
        XCTAssertLessThanOrEqual(mixed, plain / 2 + 1)
    }

    func testScrollingWrappedRowsShapesNothingOnMainAndNeverWalksTheList() throws {
        let view = try makeChat()
        view.text.cacheLimit = 1000
        settle(view)
        let scroll = view.firstScroll()!
        let layouts = view.text.mainLayouts
        var sender: TextKey?
        view.tree.forEachDescendant { if $0.style.text == "Sender number 0" { sender = TextSystem.key(text: $0.style.text, like: $0) } }
        let first = try XCTUnwrap(sender)
        XCTAssertFalse(view.text.cachedBoxes(first, \.isEmpty))
        for _ in 0..<120 {
            view.scroll(scroll, by: 37)
            settle(view)
        }
        for _ in 0..<30 {
            view.scroll(scroll, by: 700)
            settle(view)
        }
        XCTAssertGreaterThan(scroll.scrollOffset.y, 25000)
        XCTAssertEqual(view.text.mainLayouts - layouts, 0, "rows reached by scrolling find their text shaped by the background warm")
        XCTAssertTrue(view.text.cachedBoxes(first, \.isEmpty), "the text cache evicted while scrolling")
    }

    func testScrollingLongSpansShapesNothingOnMainAndMatchesAColdLayout() throws {
        let source = """
        state posts = []
        ScrollView {
            List(spacing: 10) {
                for p in posts key p.id {
                    VStack(alignment: .leading) {
                        Text(spans: p.spans).markdown(.rich).font(size: 14).lineHeight(1.35).fillWidth()
                    }.padding(14).fillWidth()
                }
            }
        }
        """
        let posts = (0..<200).map { i -> Value in
            let spans = (0..<(i % 5 == 4 ? 1 : 12)).map { j -> Value in
                var span: [String: Value] = ["text": .string("\(OffMainLayoutTests.messages[(i + j) % 7]) #\(i) ")]
                if j % 3 == 1 { span["weight"] = .string("semibold") }
                if j % 3 == 2 { span["link"] = .string("https://example.com/\(i)") }
                return .record(LoomRecord(span))
            }
            return .record(["id": .int(i), "spans": .list(spans)])
        }
        let view = try openPage(source, width: 420, height: 720, state: ["posts": .list(posts)])
        view.text.sharedBoxes = nil
        view.updateNow()
        settle(view)
        let scroll = try XCTUnwrap(view.firstScroll())
        let layouts = view.text.mainLayouts
        for _ in 0..<30 {
            view.scroll(scroll, by: 400)
            settle(view)
        }
        XCTAssertGreaterThan(scroll.scrollOffset.y, 10_000)
        XCTAssertEqual(view.text.mainLayouts - layouts, 0, "long posts reached by scrolling find their spans shaped by the background warm")

        let cold = TextSystem(theme: view.theme)
        cold.sharedBoxes = nil
        var checked = 0
        view.tree.forEachDescendant { e in
            guard e.kind == .text else { return }
            let box = view.text.box(e, maxWidth: e.frame.width)
            guard let expected = cold.layout(box.key, width: box.width, generation: nil) else { return XCTFail() }
            XCTAssertEqual(box.size, expected.size)
            XCTAssertEqual(box.origins, expected.origins)
            XCTAssertEqual(box.drawnGlyphs, expected.drawnGlyphs)
            XCTAssertEqual(box.drawnPositions, expected.drawnPositions)
            XCTAssertEqual(box.links.map { $0.target }, expected.links.map { $0.target })
            checked += 1
        }
        XCTAssertGreaterThan(checked, 3)
    }

    func testRowsRealisedAboveTheViewportDoNotMoveVisibleRows() throws {
        let view = try makeChat()
        settle(view)
        let scroll = view.firstScroll()!
        view.scroll(scroll, by: 200_000)
        let jumped = rowFrames(view)
        XCTAssertGreaterThan(jumped.count, 5)
        settle(view)
        let settled = rowFrames(view)
        for (row, y) in jumped { XCTAssertEqual(settled[row], y, "row \(row) moved after the rows above it were measured") }
        var previous = settled
        for _ in 0..<60 {
            view.scroll(scroll, by: -37)
            let now = rowFrames(view)
            for (row, y) in previous { if let y2 = now[row] { XCTAssertEqual(y2 - y, 37, "row \(row) moved by more than the scroll") } }
            settle(view)
            let after = rowFrames(view)
            for (row, y) in now { if let y2 = after[row] { XCTAssertEqual(y2, y, "row \(row) moved while idle") } }
            previous = after
        }
    }

    func testBoxLaidOutWideServesEveryWidthDownToItsUsedWidth() {
        let system = TextSystem(theme: .light)
        let texts = OffMainLayoutTests.messages + [
            "Line one\nline two is a bit longer\n\nfour",
            "Supercalifragilisticexpialidocious is a long word that cannot break anywhere at all",
            "Emoji 👩‍👩‍👧‍👦 and ‘quotes’ — with a dash, and نص عربي mixed in",
            "**Bold** text with a [link](https://example.com) inside a sentence that wraps",
        ]
        var checked = 0
        for text in texts {
            for limit in [0, 2] {
                for markdown in ["", "bold"] {
                    let key = TextKey(text: text, font: FontSpec(), lineLimit: limit, align: limit == 2 ? .center : .start, strike: false, underline: false, markdown: markdown, ink: nil)
                    for wide in stride(from: CGFloat(60), through: 420, by: 23) {
                        guard let box = system.layout(key, width: wide, generation: nil) else { return XCTFail() }
                        for w in stride(from: box.size.width, through: wide, by: 3) where box.serves(w) {
                            let direct = system.layout(key, width: w, generation: nil)!
                            XCTAssertEqual(direct.lines.map { CTLineGetStringRange($0).location }, box.lines.map { CTLineGetStringRange($0).location }, "\(text) at \(w) vs \(wide)")
                            XCTAssertEqual(direct.keptLengths, box.keptLengths)
                            XCTAssertEqual(direct.drawnGlyphs, box.drawnGlyphs)
                            XCTAssertEqual(direct.drawnPositions, box.drawnPositions)
                            XCTAssertEqual(direct.origins, box.origins)
                            XCTAssertEqual(direct.size, box.size)
                            checked += 1
                        }
                    }
                }
            }
        }
        XCTAssertGreaterThan(checked, 1000)
    }

    func testWarmResultsFromAnOlderThemeAreDropped() {
        let system = TextSystem(theme: .light)
        let key = TextKey(text: "Stale", font: FontSpec(), lineLimit: 0, align: .start, strike: false, underline: false)
        let generation = system.currentGeneration
        system.reset()
        system.warmWrapped([(key, .greatestFiniteMagnitude), (key, 120)], generation: generation)
        XCTAssertEqual(system.warmed, 0)
        system.warmWrapped([(key, .greatestFiniteMagnitude)], generation: system.currentGeneration)
        XCTAssertEqual(system.warmed, 1)
    }

    func testSynchronousBitmapsLandInTheSameRender() throws {
        var rows: [String] = []
        for i in 0..<120 { rows.append("HStack { Text(\"Title \(i)\"); Spacer(); Text(\"Value \(i)\").color(.secondary) }.padding(8)") }
        let view = try rendered("ScrollView { VStack(spacing: 0) { \(rows.joined(separator: "\n")) } }", width: 400, height: 4800, encoded: true)
        var texts = 0
        _ = view.automationElements { _, e in
            guard e.kind == .text, let layer = view.attachmentLayer(for: e) else { return }
            texts += 1
            XCTAssertTrue(layer.contents != nil || layer.sublayers?.contains { $0 is LiveTextLayer } == true, "\(e.style.text) has no glyphs after the render that created it")
        }
        XCTAssertEqual(texts, 240)
        view.replaceTheme(.dark)
        view.updateNow()
        _ = view.automationElements { _, e in
            guard e.kind == .text else { return }
            guard let layer = view.attachmentLayer(for: e) else { return XCTFail(e.style.text) }
            let color = LoomTheme.dark.color(e.effectiveForeground, default: "text")
            if let live = layer.sublayers?.compactMap({ $0 as? LiveTextLayer }).first {
                XCTAssertEqual(live.color, color)
                XCTAssertNotNil(live.box)
            } else {
                let box = view.text.box(e, maxWidth: e.frame.width)
                let plan = TextRasterizer.plan(box, color: color, size: layer.bounds.size, scale: view.text.scale, inset: Insets(), align: e.style.textAlign, space: view.renderer.space, fitWrapped: PaintedText.canFit(box))
                XCTAssertNotNil(layer.contents)
                XCTAssertTrue(layer.contents as AnyObject? === TextRasterizer.shared.hit(plan.key, box: box))
            }
        }

        let chat = try makeChat()
        let scroll = chat.firstScroll()!
        chat.scroll(scroll, by: 90_000)
        let visible = CGRect(origin: scroll.scrollOffset, size: scroll.frame.size)
        var flat = 0
        _ = chat.automationElements { _, e in
            guard e.kind == .hstack, e.layoutParent?.kind == .list, e.frame.intersects(visible), let layer = chat.attachmentLayer(for: e) else { return }
            flat += 1
            XCTAssertNotNil(layer.contents, "a row reached by a jump is drawn in the same frame")
        }
        XCTAssertGreaterThan(flat, 5)
    }
    func testAnUpdateOfAlreadyShapedTextsKeepsEachTextsOwnBoxAndRaster() throws {
        TextLayer.drawsIntoStores = false
        defer { TextLayer.drawsIntoStores = true }
        let view = try rendered("state t = 0\nGrid(columns: 8) { for i in range(48) { Text(\"\\(t + i % 6)\").font(size: 11) } }", width: 400, height: 300, encoded: true)
        for t in [1, 0, 1] {
            set(view, "t", .int(t))
        }
        let layouts = view.text.layouts
        set(view, "t", .int(0))
        XCTAssertEqual(view.text.layouts, layouts, "every text of the update was already shaped")
        var images: [String: ObjectIdentifier] = [:]
        var texts = 0
        _ = view.automationElements { _, e in
            guard e.kind == .text else { return }
            texts += 1
            let box = view.text.box(e, maxWidth: e.frame.width)
            XCTAssertEqual(box.key.text, e.style.text)
            guard let layer = view.attachmentLayer(for: e) else { return XCTFail("text \(e.style.text) has no layer") }
            if let live = layer.sublayers?.lazy.compactMap({ $0 as? LiveTextLayer }).first {
                XCTAssertTrue(live.box === box, "text \(e.style.text) draws another text's box")
                return
            }
            guard let contents = layer.contents else { return XCTFail("text \(e.style.text) has no raster") }
            let plan = TextRasterizer.plan(box, color: view.theme.color(e.effectiveForeground, default: "text"), size: layer.bounds.size, scale: view.text.scale, inset: Insets(), align: e.style.textAlign, space: view.renderer.space, fitWrapped: PaintedText.canFit(box))
            XCTAssertTrue(contents as AnyObject === TextRasterizer.shared.hit(plan.key, box: box))
            let id = ObjectIdentifier(contents as AnyObject)
            if let shared = images[e.style.text] { XCTAssertEqual(shared, id, "equal texts share one cached raster") } else { images[e.style.text] = id }
        }
        XCTAssertEqual(texts, 48)
        XCTAssertEqual(Set(images.keys), Set((0..<6).map { "\($0)" }))
    }
    func testRecycledRowNeverShowsAnotherRowsBitmap() throws {
        let view = try rendered("ScrollView { List { for i in range(3000) { HStack { Text(\"Row \\(i)\"); Spacer() }.padding(h: 14, v: 10) } } }", width: 400, height: 600, encoded: true)
        settle(view)
        var old: [ObjectIdentifier] = []
        _ = view.automationElements { _, e in
            if let c = view.attachmentLayer(for: e)?.contents { old.append(ObjectIdentifier(c as AnyObject)) }
        }
        XCTAssertGreaterThan(old.count, 10)
        let scroll = view.firstScroll()!
        view.scroll(scroll, by: 60_000)
        let visible = CGRect(origin: scroll.scrollOffset, size: scroll.frame.size)
        var rows = 0
        _ = view.automationElements { _, e in
            guard e.kind == .hstack, e.frame.intersects(visible), let layer = view.attachmentLayer(for: e) else { return }
            rows += 1
            if let c = layer.contents { XCTAssertFalse(old.contains(ObjectIdentifier(c as AnyObject)), "row \(e.parent?.locals.last?.asInt ?? -1) shows the bitmap of a row it was recycled from") }
        }
        XCTAssertGreaterThan(rows, 10)
    }
}

import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class DirectTextScrollTests: LoomUITestCase {
    private func makeChat() throws -> LoomMacPageView {
        try shown(openPage(Self.fixture("text-scroll"), width: 420, height: 720, encoded: true))
    }

    private func messages() throws -> [String] {
        let view = try makeChat()
        let texts = try list(view, "messages").map { try XCTUnwrap($0.asString) }
        return try XCTUnwrap(texts.count == 7 ? texts : nil)
    }

    private func settle(_ view: LoomMacPageView) {
        for _ in 0..<12 {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002))
        }
    }

    private func rowFrames(_ view: LoomMacPageView) -> [String: CGFloat] {
        let rows = view.elements { $0.style.id.hasPrefix("row-") && $0.frame.intersects(view.bounds) }
        return Dictionary(uniqueKeysWithValues: rows.map { ($0.style.id, $0.frame.minY) })
    }

    func testScrollingWrappedRowsEvictsTheFirstOnes() throws {
        let view = try makeChat()
        view.text.cacheLimit = 1000
        settle(view)
        let scroll = try XCTUnwrap(view.firstScroll())
        let sender = try XCTUnwrap(view.elements(where: { $0.style.text == "Sender number 0" }).first)
        let first = TextSystem.key(text: sender.style.text, like: sender)
        XCTAssertFalse(view.text.cachedBoxes(first, \.isEmpty))
        for _ in 0..<120 {
            view.scroll(scroll, by: 37)
            settle(view)
        }
        for _ in 0..<30 {
            view.scroll(scroll, by: 700)
            settle(view)
        }
        XCTAssertGreaterThan(try XCTUnwrap(view.firstScroll()).scrollOffset.y, 25000)
        XCTAssertTrue(view.text.cachedBoxes(first, \.isEmpty), "the text cache evicted while scrolling")
    }

    func testScrollingLongSpansMatchesAColdLayout() throws {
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
        }.id("postsList")
        """
        let messages = try messages()
        let posts = (0..<200).map { i -> Value in
            let spans = (0..<(i % 5 == 4 ? 1 : 12)).map { j -> Value in
                var span: [String: Value] = ["text": .string("\(messages[(i + j) % 7]) #\(i) ")]
                if j % 3 == 1 { span["weight"] = .string("semibold") }
                if j % 3 == 2 { span["link"] = .string("https://example.com/\(i)") }
                return .record(LoomRecord(span))
            }
            return .record(["id": .int(i), "spans": .list(spans)])
        }
        let view = try shown(openPage(source, width: 420, height: 720, state: ["posts": .list(posts)]))
        view.text.sharedBoxes = nil
        view.updateNow()
        settle(view)
        let scroll = try XCTUnwrap(view.firstScroll())
        for _ in 0..<30 {
            view.scroll(scroll, by: 400)
            settle(view)
        }
        XCTAssertGreaterThan(try XCTUnwrap(view.firstScroll()).scrollOffset.y, 10_000)

        let cold = TextSystem(theme: view.theme)
        cold.sharedBoxes = nil
        var checked = 0
        view.tree.forEachDescendant { e in
            guard e.kind == .text else { return }
            let box = view.text.box(e, maxWidth: e.frame.width)
            guard let expected = cold.layout(box.key, width: box.width, generation: nil) else { return XCTFail() }
            assertTextGeometry(box, expected)
            XCTAssertEqual(box.links.map { $0.target }, expected.links.map { $0.target })
            checked += 1
        }
        XCTAssertGreaterThan(checked, 3)
    }

    func testRowsRealisedAboveTheViewportDoNotMoveVisibleRows() throws {
        let view = try makeChat()
        settle(view)
        let scroll = try XCTUnwrap(view.firstScroll())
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

    func testBoxLaidOutWideServesEveryWidthDownToItsUsedWidth() throws {
        let system = TextSystem(theme: .light)
        let texts = try messages() + [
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
                            XCTAssertEqual(direct.lines.dropLast(direct.truncated ? 1 : 0).map(\.characterRange.length),
                                           box.lines.dropLast(box.truncated ? 1 : 0).map(\.characterRange.length))
                            assertTextGeometry(direct, box)
                            checked += 1
                        }
                    }
                }
            }
        }
        XCTAssertGreaterThan(checked, 1000)
    }

    func testPlainTextLandsInTheSameRender() throws {
        var rows: [String] = []
        for i in 0..<120 { rows.append("HStack { Text(\"Title \(i)\"); Spacer(); Text(\"Value \(i)\").color(.secondary) }.padding(8)") }
        let view = try shown(openPage("ScrollView { VStack(spacing: 0) { \(rows.joined(separator: "\n")) } }", width: 400, height: 4800, encoded: true))
        for theme in [LoomTheme.light, .dark] {
            if theme.isDark {
                view.replaceTheme(theme)
                view.updateNow()
            }
            let texts = view.elements { $0.kind == .text }
            XCTAssertEqual(texts.count, 240)
            for e in texts {
                let layer = try XCTUnwrap(view.attachmentLayer(for: e))
                let ink = try XCTUnwrap(layer.sublayers?.first as? CATextLayer)
                XCTAssertEqual(ink.string as? String, e.style.text)
                XCTAssertEqual(ink.foregroundColor, theme.color(e.effectiveForeground, default: "text"))
            }
        }

        let chat = try makeChat()
        let scroll = try XCTUnwrap(chat.firstScroll())
        chat.scroll(scroll, by: 90_000)
        let reached = rowFrames(chat)
        XCTAssertGreaterThan(reached.count, 5)
        for row in reached.keys {
            let number = String(row.dropFirst(4))
            let labels = chat.attachmentLayers(id: row).dropFirst()
            XCTAssertEqual(labels.count, 3)
            for layer in labels {
                if let plain = layer.sublayers?.first as? CATextLayer {
                    XCTAssertNotNil(plain.string)
                } else if let live = layer.sublayers?.first as? LiveTextLayer {
                    XCTAssertNotNil(live.box)
                } else {
                    XCTAssertNotNil(layer.contents)
                }
            }
            XCTAssertEqual((labels.first?.sublayers?.first as? CATextLayer)?.string as? String, "Sender number " + number)
        }
    }

    func testAnUpdateOfAlreadyShapedTextsKeepsEachTextsOwnBoxAndRaster() throws {
        TextLayer.drawsIntoStores = false
        defer { TextLayer.drawsIntoStores = true }
        for modifier in ["", ".markdown(.rich)"] {
            let view = try shown(openPage("state t = 0\nGrid(columns: 8) { for i in range(48) { Text(\"\\(t + i % 6)\").font(size: 11)\(modifier) } }", width: 400, height: 300, encoded: true))
            for t in [1, 0, 1] {
                set(view, "t", .int(t))
            }
            let layouts = view.text.layouts
            set(view, "t", .int(0))
            XCTAssertEqual(view.text.layouts, layouts, "every text of the update was already shaped")
            var images: [String: ObjectIdentifier] = [:]
            var texts = 0
            var plain: Set<String> = []
            _ = view.automationElements { _, e in
                guard e.kind == .text else { return }
                texts += 1
                let box = view.text.box(e, maxWidth: e.frame.width)
                XCTAssertEqual(box.key.text, e.style.text)
                guard let layer = view.attachmentLayer(for: e) else { return XCTFail("text \(e.style.text) has no layer") }
                if let label = layer.sublayers?.first as? CATextLayer {
                    XCTAssertTrue(modifier.isEmpty)
                    XCTAssertEqual(label.string as? String, e.style.text)
                    plain.insert(e.style.text)
                    return
                }
                if let live = layer.sublayers?.lazy.compactMap({ $0 as? LiveTextLayer }).first {
                    XCTAssertTrue(live.box === box, "text \(e.style.text) draws another text's box")
                    return
                }
                guard let contents = layer.contents else { return XCTFail("text \(e.style.text) has no raster") }
                let plan = TextRasterizer.plan(box, color: view.theme.color(e.effectiveForeground, default: "text"), size: layer.bounds.size, scale: view.text.scale, inset: Insets(), align: e.style.textAlign, space: view.renderer.space, fitWrapped: PaintedText.canFit(box))
                XCTAssertTrue(contents as AnyObject === TextRasterizer.shared.hit(plan, box: box))
                let id = ObjectIdentifier(contents as AnyObject)
                if let shared = images[e.style.text] { XCTAssertEqual(shared, id, "equal texts share one cached raster") } else { images[e.style.text] = id }
            }
            XCTAssertEqual(texts, 48)
            XCTAssertEqual(modifier.isEmpty ? plain : Set(images.keys), Set((0..<6).map { "\($0)" }))
        }
    }

    func testRecycledRowNeverShowsAnotherRowsLabel() throws {
        let view = try shown(openPage("ScrollView { List { for i in range(3000) { HStack { Text(\"Row \\(i)\"); Spacer() }.padding(h: 14, v: 10) } } }", width: 400, height: 600, encoded: true))
        settle(view)
        func visibleRows() throws -> [String] {
            let texts = view.elements { $0.kind == .text && $0.frame.intersects(view.bounds) }
            XCTAssertGreaterThan(texts.count, 10)
            return try texts.map { e in
                let layer = try XCTUnwrap(view.attachmentLayer(for: e)?.sublayers?.first as? CATextLayer)
                let label = try XCTUnwrap(layer.string as? String)
                XCTAssertEqual(label, e.style.text)
                return label
            }
        }
        let old = try Set(visibleRows())
        view.scroll(try XCTUnwrap(view.firstScroll()), by: 60_000)
        XCTAssertTrue(try old.isDisjoint(with: visibleRows()))
    }
}

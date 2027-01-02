import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class RenderBugTests: XCTestCase {
    func render(_ source: String, width: CGFloat = 400, height: CGFloat = 600) throws -> (LoomMacPageView, NSWindow) {
        let view = try openPage(source, width: width, height: height, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    func index(_ view: LoomMacPageView, _ id: String) throws -> Int {
        let l = try XCTUnwrap(view.attachmentLayers(id: id).first, id)
        return try XCTUnwrap(l.superlayer?.sublayers?.firstIndex { $0 === l }, id)
    }

    func testLayerInsertedByIfStaysBelowLaterSiblings() throws {
        let (view, window) = try render("""
        state on = false
        VStack(spacing: 8, alignment: .leading) {
            Text("toggle").padding(10).background("#dddddd").id("toggle")
            ZStack {
                if on { Rect().fillWidth().fillHeight().cornerRadius(20).background("#e0efff").id("bg") }
                Text("5").id("fg")
            }.frame(width: 52, height: 40)
            ZStack {
                if on { VStack { Rect().frame(width: 20, height: 20).background("#ff0000").id("nested") } }
                Rect().frame(width: 30, height: 30).background("#00ff00").id("cover")
            }.frame(width: 52, height: 40).background("#ffffff")
            Spacer()
        }.padding(10)
        """)
        set(view, "on", .bool(true))
        XCTAssertLessThan(try index(view, "toggle"), try index(view, "bg"))
        XCTAssertLessThan(try index(view, "bg"), try index(view, "fg"))
        XCTAssertLessThan(try index(view, "nested"), try index(view, "cover"))
        set(view, "on", .bool(false))
        set(view, "on", .bool(true))
        XCTAssertLessThan(try index(view, "bg"), try index(view, "fg"))
        XCTAssertLessThan(try index(view, "nested"), try index(view, "cover"))
        _ = window
    }

    func testItemInsertedIntoAZStackForEachKeepsDocumentOrder() throws {
        let (view, window) = try render("""
        state items = ["a", "c"]
        ZStack {
            for x in items { Rect().frame(width: 40, height: 40).background("#ff000040").id(x) }
        }.frame(width: 100, height: 100).background("#ffffff")
        """)
        set(view, "items", .list([.string("a"), .string("b"), .string("c")]))
        XCTAssertLessThan(try index(view, "a"), try index(view, "b"))
        XCTAssertLessThan(try index(view, "b"), try index(view, "c"))
        set(view, "items", .list([.string("z"), .string("a"), .string("b"), .string("c")]))
        XCTAssertLessThan(try index(view, "z"), try index(view, "a"))
        _ = window
    }

    func testPathMorphInsideAMaskKeepsTheContentTiming() throws {
        let (view, window) = try render("""
        state t = 0
        state ps = ["M0 0 L100 50 L200 0", "M0 50 L100 0 L200 50", "M0 20 L100 30 L200 10"]
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 50).fill("red").mask { Path(ps[t]).frame(width: 200, height: 50).fill(.text).animation(duration: 0.5, curve: "linear").id("area") }
            Path(ps[t]).frame(width: 200, height: 50).border("#007aff", 1).animation(duration: 0.5, curve: "linear").id("line")
        }.frame(width: 200, height: 50)
        """)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        func shape(_ id: String) throws -> CAShapeLayer {
            try XCTUnwrap((view.attachmentLayer(id: id))?.sublayers?.compactMap { $0 as? CAShapeLayer }.first, id)
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        for (step, wait) in [(1, 0.2), (2, 0.0)] {
            set(view, "t", .int(step))
            let area = try XCTUnwrap(try shape("area").animation(forKey: "path") as? CABasicAnimation)
            let line = try XCTUnwrap(try shape("line").animation(forKey: "path") as? CABasicAnimation)
            XCTAssertEqual(area.duration, line.duration)
            XCTAssertEqual(area.beginTime, line.beginTime)
            XCTAssertEqual(area.timingFunction, line.timingFunction)
            XCTAssertEqual(area.fromValue as! CGPath?, line.fromValue as! CGPath?, "step \(step): the mask starts where the line is")
            XCTAssertEqual(try shape("area").path, try shape("line").path)
            RunLoop.main.run(until: Date().addingTimeInterval(wait))
        }
    }
}

final class RendererTests: LoomUITestCase {
    let source = """
    state count = 3000
    state selected = -1
    ScrollView {
        List {
            for i in range(count) {
                HStack(spacing: 10) {
                    ZStack { Circle().id("circle" + str(i)).frame(width: 36, height: 36).fill(.accent); Text("U").id("initial" + str(i)).color(.white) }
                    VStack(spacing: 2, alignment: .leading) { Text("Row \\(i)").id("title" + str(i)).font(.headline); Text(i % 2 == 0 ? "online" : "offline").id("status" + str(i)).color(.secondary) }
                    Spacer()
                    if selected == i { Image("checkmark").id("check" + str(i)) }
                }.id("row" + str(i)).padding(8).onTap { selected = i }
            }
        }
    }
    """

    func makeView() throws -> LoomMacPageView {
        shown(try openPage(source, encoded: true))
    }

    func assertVisibleRowsComplete(_ view: LoomMacPageView, file: StaticString = #filePath, line: UInt = #line) {
        let rows = view.visibleRows().map(\.index)
        guard !rows.isEmpty else { return XCTFail("no visible rows", file: file, line: line) }
        let selection = view.runtime.value(of: "selected")?.asInt
        for row in rows {
            let ids = ["circle", "initial", "title", "status"] + (selection == row ? ["check"] : [])
            for id in ids {
                let name = id + String(row)
                XCTAssertTrue(view.attachmentLayers(id: name).contains { $0.superlayer != nil }, "missing layer for \(name)", file: file, line: line)
            }
        }
        XCTAssertGreaterThan(rows.count, 8, file: file, line: line)
    }

    #if DEBUG || LOOM_BENCH
    func testEmptyLayersShowTheWindowBackgroundOffscreen() throws {
        let window = keepWindow(frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        window.backgroundColor = NSColor(srgbRed: 0, green: 1, blue: 0, alpha: 1)
        window.contentView?.wantsLayer = true
        let image = try XCTUnwrap(LoomHeadless.image(of: window))
        XCTAssertEqual(Array(try XCTUnwrap(image.dataProvider?.data as Data?).prefix(4)), [0, 255, 0, 255])
    }
    #endif

    func testScrollingKeepsVisibleRowsComplete() throws {
        let view = try makeView()
        assertVisibleRowsComplete(view)
        let scroll = try XCTUnwrap(view.firstScroll())
        for step in [37.0, 400, 400, 1200, -900, 5000, -4800, 20000, 60000, -1000] {
            view.scroll(scroll, by: CGFloat(step))
            assertVisibleRowsComplete(view)
            pumpIdle(view)
            assertVisibleRowsComplete(view)
        }
    }

    func testSelectionTouchesOneRowAndKeepsMemoryBounded() throws {
        let view = try makeView()
        pumpIdle(view)
        let scroll = try XCTUnwrap(view.firstScroll())
        for _ in 0..<60 {
            view.scroll(scroll, by: 300)
            pumpIdle(view)
        }
        XCTAssertLessThan(view.runtime.liveElements, 1200, "far rows are unrealized")
        XCTAssertLessThan(view.elements(where: { _ in true }, limit: 1200).count, 1200)
        let root = try XCTUnwrap(view.layer), mounted = Set(layers(root))
        XCTAssertGreaterThan(mounted.count, 12)
        set(view, "selected", .int(Int(scroll.scrollOffset.y / 52) + 2))
        assertVisibleRowsComplete(view)
        XCTAssertLessThanOrEqual(Set(layers(root)).subtracting(mounted).count, 12)
    }

    func testThemeSwitchRepaints() throws {
        let view = try makeView()
        view.update(theme: LoomUIContext(theme: .dark, localize: { $0 }))
        view.updateNow()
        assertVisibleRowsComplete(view)
        XCTAssertEqual(view.display.backgroundColor, LoomTheme.dark.colors["background"])
    }

    func testHidingLayerlessLeavesDoesNotDetach() throws {
        let view = try openPage("""
        state hide = false
        VStack {
            Spacer().frame(height: 20).id("spacer").hidden(hide)
            VStack {}.frame(height: 20).id("stack").hidden(hide)
        }
        """, width: 100, height: 100)
        view.updateNow()
        let leaves = try ["spacer", "stack"].map { try XCTUnwrap(view.element(id: $0)) }
        for leaf in leaves {
            XCTAssertNotNil(view.pageRect(id: leaf.style.id))
            XCTAssertTrue(view.attachmentLayers(id: leaf.style.id).isEmpty)
            XCTAssertTrue(leaf.children.isEmpty)
        }
        let root = try XCTUnwrap(view.layer), attached = layers(root)

        set(view, "hide", .bool(true))

        XCTAssertTrue(leaves.allSatisfy { view.pageRect(id: $0.style.id, skipHidden: true) == nil })
        XCTAssertEqual(layers(root), attached)
    }

    func testTapRunsAction() throws {
        let view = try makeView()
        let frame = try XCTUnwrap(view.pageRect(id: "row0"))
        click(view, CGPoint(x: frame.midX, y: frame.midY))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "selected"), .int(0))
    }

    private func layers(_ root: CALayer) -> [CALayer] {
        [root] + (root.sublayers ?? []).flatMap(layers)
    }

    func testOnlySourceOpens() throws {
        for name in ["contacts", "dashboard", "premium", "settings", "showcase", "todo"] {
            let source = Data(try Self.fixture("demos/\(name)").utf8)
            let binary = try LoomCompiler.compile(String(decoding: source, as: UTF8.self)).encoded()
            XCTAssertTrue(LoomFile.canOpen(fileName: "\(name).LOOM"))
            XCTAssertFalse(LoomFile.canOpen(fileName: "\(name).loomb"))
            XCTAssertThrowsError(try LoomFile.load(binary, fileName: "\(name).LOOMB"))
            XCTAssertThrowsError(try LoomFile.load(binary, fileName: "\(name).loom"))
            let view = openPage(document: try LoomFile.load(source, fileName: "\(name).loom"), theme: .light, frame: NSRect(x: 0, y: 0, width: 440, height: 720))
            view.updateNow()
            XCTAssertGreaterThan(layers(try XCTUnwrap(view.layer)).count - 1, 5, name)
        }
        XCTAssertFalse(LoomFile.canOpen(fileName: "a.html"))
    }

    func testTabCyclesControlsAndSpaceActivates() throws {
        let view = try openPage("""
        state on = false
        state n = 0
        VStack { Button("A") { n += 1 }; Toggle(isOn: $on); Text("x") }
        """, width: 300, height: 200)
        view.updateNow()
        func key(_ code: UInt16, shift: Bool = false) {
            let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: shift ? [.shift] : [], timestamp: 0, windowNumber: 0, context: nil, characters: " ", charactersIgnoringModifiers: " ", isARepeat: false, keyCode: code)!
            view.keyDown(with: e)
            view.updateNow()
        }
        func focused() throws -> Int {
            var reply = try XCTUnwrap(view.session.handle?.observe([.string("keyboardFocus")]))
            _ = try XCTUnwrap(reply.integer(8))
            return try XCTUnwrap(reply.count())
        }
        let button = try XCTUnwrap(view.elements(where: { $0.kind == .button }).first)
        let toggle = try XCTUnwrap(view.elements(where: { $0.kind == .toggle }).first)
        let plain = try pixels(view)
        key(48)
        XCTAssertEqual(try focused(), Int(button.node))
        XCTAssertNotEqual(try pixels(view), plain)
        key(49)
        XCTAssertEqual(view.runtime.value(of: "n"), .int(1))
        key(48)
        XCTAssertEqual(try focused(), Int(toggle.node))
        key(36)
        XCTAssertEqual(view.runtime.value(of: "on"), .bool(true))
        key(48, shift: true)
        XCTAssertEqual(try focused(), Int(button.node))
        let withRing = try pixels(view)
        key(48)
        XCTAssertNotEqual(try pixels(view), withRing)
    }

    let bundled = """
    state on = false
    VStack { Text("bundled"); Toggle(value: on) }
    """

    func tempDir() -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("loom-resolver-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: url) }
        return url
    }

    func testBundledWithoutOverride() throws {
        let (doc, origin) = try LoomScreenResolver(directory: tempDir(), prelude: nil).resolve(id: "a", bundled: bundled)
        XCTAssertEqual(origin, .bundled)
        XCTAssertEqual(doc.state.map { $0.name }, ["on"])
    }

    func testOverrideKeepingTheContractWins() throws {
        let dir = tempDir()
        try "state on = true\nstate extra = 1\nHStack { Text(\"mine\"); Toggle(value: on) }".write(to: dir.appendingPathComponent("a.loom"), atomically: true, encoding: .utf8)
        let (doc, origin) = try LoomScreenResolver(directory: dir, prelude: nil).resolve(id: "a", bundled: bundled)
        XCTAssertEqual(origin, .override(dir.appendingPathComponent("a.loom")))
        XCTAssertTrue(doc.has(.hstack))
    }

    func testOverrideBreakingTheContractOrNotCompilingFallsBack() throws {
        let dir = tempDir()
        try "VStack { Text(\"no state\") }".write(to: dir.appendingPathComponent("a.loom"), atomically: true, encoding: .utf8)
        let (_, o1) = try LoomScreenResolver(directory: dir, prelude: nil).resolve(id: "a", bundled: bundled)
        guard case .rejectedOverride(_, let why) = o1 else { return XCTFail() }
        XCTAssertTrue(why.contains("on"))
        try "VStack {".write(to: dir.appendingPathComponent("a.loom"), atomically: true, encoding: .utf8)
        let (doc, o2) = try LoomScreenResolver(directory: dir, prelude: nil).resolve(id: "a", bundled: bundled)
        guard case .rejectedOverride = o2 else { return XCTFail() }
        XCTAssertEqual(doc.state.map { $0.name }, ["on"])
    }

    func testBinaryOverrideIsRejectedAndExportStillWorks() throws {
        let dir = tempDir()
        try LoomCompiler.compile("state on = false\nText(\"bin\")").encoded().write(to: dir.appendingPathComponent("b.loomb"))
        let resolver = LoomScreenResolver(directory: dir, prelude: nil)
        let (doc, origin) = try resolver.resolve(id: "b", bundled: bundled)
        XCTAssertEqual(origin, .rejectedOverride(dir.appendingPathComponent("b.loomb"), "only .loom source files are accepted"))
        XCTAssertEqual(doc.state.map { $0.name }, ["on"])
        _ = resolver.exportDefault(id: "b", source: bundled)
        XCTAssertEqual(try String(contentsOf: dir.appendingPathComponent("b.default.loom"), encoding: .utf8), bundled)
    }

    func testNestedOpacityCompositesTheGroupSeparatelyFromItsSibling() throws {
        let view = try hostedPage("""
        state dim = true
        List {
            HStack {
                ZStack {
                    Rect().frame(width: 32, height: 32).fill(.accent).id("back")
                    Text("A").id("front")
                }.opacity(dim ? 0.5 : 1).id("group")
                Text("Outside").id("sibling")
            }.id("row")
        }
        """)
        let group = try XCTUnwrap(view.attachmentLayer(id: "group"))
        XCTAssertEqual(group.opacity, 0.5)
        XCTAssertTrue(try XCTUnwrap(view.attachmentLayer(id: "front")).superlayer === group)
        XCTAssertTrue(try XCTUnwrap(view.attachmentLayer(id: "back")).superlayer === group)
        XCTAssertFalse(try XCTUnwrap(view.attachmentLayer(id: "sibling")).superlayer === group)
    }

    private func make(_ count: String = "12", animated: Bool = false) throws -> LoomMacPageView {
        let animation = animated ? ".animation(0.2)" : ""
        let source = """
        state count = "\(count)"
        VStack(spacing: 4) {
            HStack(spacing: 0) { Text(count).font(size: 12, weight: .medium).color("#ffffff").padding(h: 4) }.justify(.center).frame(minWidth: 20, height: 20).background(.accent).cornerRadius(10, curve: "drawn")\(animation).id("a")
            HStack(spacing: 0) { Text(count).font(size: 12, weight: .medium).color("#ffffff").padding(h: 4) }.justify(.center).frame(minWidth: 20, height: 20).background(.accent).cornerRadius(10, curve: "drawn")\(animation).id("b")
        }
        """
        return try openPage(source, width: 200, height: 100, encoded: true)
    }

    func testSharedBitmapFollowsTheSpanColorsOfItsTheme() throws {
        let source = """
        VStack {
            HStack(spacing: 0) { Text(spans: [["text": "new", "background": "accent"]]).color("#ffffff") }.frame(minWidth: 40, height: 20).background("#222222").cornerRadius(10, curve: "drawn").id("a")
        }
        """
        let document = try Document(data: LoomCompiler.compile(source).encoded())
        func bitmap(_ accent: CGColor) throws -> Data {
            var theme = LoomTheme.light
            theme.colors["accent"] = accent
            let view = openPage(document: document, theme: theme, frame: NSRect(x: 0, y: 0, width: 200, height: 100))
            view.updateNow()
            return try pixels(view)
        }
        let red = try bitmap(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        let green = try bitmap(CGColor(srgbRed: 0, green: 1, blue: 0, alpha: 1))
        XCTAssertNotEqual(red, green)
    }

    func testAnimatedDrawnBoxKeepsItsLayers() throws {
        let view = try make(animated: true)
        let parts = view.attachmentLayers(id: "a").flatMap(layers)
        XCTAssertTrue(parts.contains { $0.contents != nil })
        XCTAssertGreaterThan(parts.count, 1)
    }

    func testGridTextDrawsOncePerCellAndRecolors() throws {
        LoomCaches.purge()
        let source = """
        state items = [
            ["id": 0, "title": "😀", "premium": true],
            ["id": 1, "title": "😀", "premium": false],
            ["id": 2, "title": "😀", "premium": true]
        ]
        ScrollView {
            LazyGrid(columns: 4, spacing: 4, cellHeight: 44) {
                for it in items key it.id {
                    ZStack { Text(it.title).font(size: 28).id("glyph\\(it.id)") }.fillWidth().fillHeight().background(it.premium ? "accent@0.1" : "clear").cornerRadius(10).transition("pop").id("c\\(it.id)")
                }
            }
        }
        """
        let view = try rendered(source, width: 220, height: 120, encoded: true)
        let solid = try XCTUnwrap(view.attachmentLayers(id: "c0").first { $0.cornerRadius == 10 })
        XCTAssertTrue(view.attachmentLayers(id: "c1").allSatisfy { $0.backgroundColor == nil })
        let glyphs = try (0..<3).map { i in
            let text = view.attachmentLayers(id: "glyph\(i)")
            XCTAssertEqual(text.count, 1)
            return try bytes(XCTUnwrap(view.snapshot(id: "glyph\(i)")))
        }
        XCTAssertFalse(glyphs[1].isEmpty)
        XCTAssertTrue(glyphs[0] == glyphs[2], "the same glyph should rasterize identically")
        let lightBg = try XCTUnwrap(solid.backgroundColor)
        var dark = LoomTheme.dark
        dark.colors["accent"] = CGColor(srgbRed: 0.9, green: 0.2, blue: 0.3, alpha: 1)
        view.update(theme: LoomUIContext(theme: dark, localize: { $0 }))
        view.updateNow()
        let darkBg = try XCTUnwrap(solid.backgroundColor)
        XCTAssertNotEqual(lightBg, darkBg)
    }

    func testShadowFollowsCornersSetWithLabelledArguments() throws {
        let source = """
        VStack(spacing: 4) {
            Rect().background("#ff0000").frame(width: 40, height: 40).cornerRadius(16, curve: "continuous").shadow(8).id("number")
            Rect().background("#ff0000").frame(width: 40, height: 40).cornerRadius(topLeading: 16, topTrailing: 16).shadow(radius: 8).id("record")
        }
        """
        let view = try rendered(source, width: 100, height: 100, encoded: true)
        for (id, roundsBottom) in [("number", true), ("record", false)] {
            let path = try XCTUnwrap(view.attachmentLayers(id: id).flatMap(layers).compactMap(\.shadowPath).first)
            let box = path.boundingBoxOfPath
            XCTAssertEqual(box.size, CGSize(width: 40, height: 40), id)
            XCTAssertFalse(path.contains(CGPoint(x: box.minX + 1, y: box.minY + 1)), id)
            XCTAssertEqual(path.contains(CGPoint(x: box.minX + 1, y: box.maxY - 1)), !roundsBottom, id)
        }
    }

    func testAPlateAppearingInALazyRowGoesUnderTheRowsContent() throws {
        let view = try rendered("""
        state selected = ""
        ScrollView {
            List(spacing: 0) {
                for id in ["a", "b", "c"] key id {
                    ZStack(alignment: .topLeading) {
                        if selected == id { HStack(spacing: 0) { Spacer() }.frame(height: 64).fillWidth().background("accent").cornerRadius(14).id("plate-" + id) }
                        Circle().frame(width: 50, height: 50).fill(.separator).id("avatar-" + id)
                        Text("Row " + id).margin(leading: 70, top: 10).animation(duration: 0.2).id("title-" + id)
                    }.frame(height: 70).fillWidth().onTap { selected = id }
                }
            }
        }
        """, width: 300, height: 400)
        set(view, "selected", .string("b"))
        func layer(_ view: LoomMacPageView, _ id: String) throws -> CALayer {
            try XCTUnwrap(view.attachmentLayer(id: id), id)
        }
        let plate = try layer(view, "plate-b")
        let host = try XCTUnwrap(plate.superlayer)
        let order = host.sublayers ?? []
        let plateIndex = try XCTUnwrap(order.firstIndex { $0 === plate })
        for id in ["avatar-b", "title-b"] {
            let content = try layer(view, id)
            var top = content
            while let parent = top.superlayer, parent !== host { top = parent }
            let index = try XCTUnwrap(order.firstIndex { $0 === top }, id)
            XCTAssertLessThan(plateIndex, index, "\(id) must stay above the plate that appeared under it")
        }
        let next = try layer(view, "avatar-c")
        var nextTop = next
        while let parent = nextTop.superlayer, parent !== host { nextTop = parent }
        if let nextIndex = order.firstIndex(where: { $0 === nextTop }) {
            XCTAssertLessThan(plateIndex, nextIndex)
        }
    }

    private static let fields = """
    alpha amount angle at begin birthRate blur bounce brightness cap clearance cornerRadius damping delay duration edge end enter first from gap grow head height hold \
    intensity keep length lifetime limit line lineWidth margin mass max maxAngle min mode offset opacity origin overlap padding peak period perspective phase progress \
    radius reach repeat response rotation sampleAt samples saturation scale seenWidth size spacing speed spring springDuration start stiffness step strength stroke \
    target threshold tick tintAlpha to top travel turns unseen upload value velocity width x xAcceleration y yAcceleration z
    """.split(separator: " ").map(String.init)

    private static let words: [String: Value] = [
        "axis": "x", "color": "accent", "colors": ["accent", "red"], "curve": "linear", "fill": "accent", "image": "plus", "shape": "circle", "text": "abc", "type": "linear"
    ]

    private static func page(_ kind: NodeKind, _ key: PropKey) throws -> Document {
        let names = ["v", "accent", "abc", "red"].reduce(into: [4] as [UInt8]) { $0 += [UInt8($1.utf8.count)] + Array($1.utf8) }
        let fixed: [(PropKey, [UInt8])] = [(.width, [3, 160, 1]), (.height, [3, 80]), (.background, [5, 1]), (.text, [5, 2])]
        var props: [[UInt8]] = fixed.filter { $0.0 != key }.map { [UInt8($0.0.rawValue), 0] + $0.1 }
        props.append([UInt8(truncatingIfNeeded: key.rawValue), UInt8(key.rawValue >> 8) << 2 | 1, 0])
        let parts: [[UInt8]] = [Document.magic, [9, 0], names, [0, 0, 1, 0, 0, 0, 1, 1, 1, 0, 0, 2], [kind.rawValue, 0, UInt8(props.count)]]
        let child: [UInt8] = [1, 1, NodeKind.rect.rawValue, 0, 1, UInt8(PropKey.background.rawValue), 0, 5, 3, 0]
        return try Document(data: Data((parts + props + [child, [0, 0, 0, 7, 0, 0]]).joined()))
    }

    func testNoNumberInAnyPropertyStopsTheRenderer() throws {
        let window = keepWindow(frame: NSRect(x: 0, y: 0, width: 200, height: 120))
        let handled: Set<PropKey> = [.onTap, .onChange, .binding, .condition, .items, .key, .onMenu, .onLink, .onDrag, .onMove, .onLongPress, .onAccessibilityAction, .onReveal, .onSwipe, .onHover, .onRemove, .onScrub, .onDrop, .onDropHover, .onPage]
        let numbers: [Double] = [.nan, .infinity, -1e300, 1e300]
        for key in PropKey.allCases where !handled.contains(key) {
            for kind in [NodeKind.vstack, .text, .rect, .slider] {
                try autoreleasepool {
                    let view = try openPage(document: Self.page(kind, key), frame: NSRect(x: 0, y: 0, width: 200, height: 120))
                    window.contentView = view
                    for number in numbers {
                        let record = Value.record(LoomRecord(Dictionary(uniqueKeysWithValues: Self.fields.map { ($0, Value.double(number)) }).merging(Self.words) { $1 }))
                        for value in [Value.double(number), [.double(number), .double(number), .double(number), .double(number)], record] {
                            set(view, "v", value)
                            CATransaction.flush()
                        }
                    }
                }
            }
        }
        window.contentView = nil
    }

    func testNoNumberInADocumentStopsTheRenderer() throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let pattern = try XCTUnwrap(context.makeImage())
        var theme = LoomTheme.light
        theme.images = { $0 == "pattern" ? pattern : nil }
        let window = keepWindow(frame: NSRect(x: 0, y: 0, width: 200, height: 120))
        for source in [
            #"Rect().frame(width: 80, height: 12).gradient(type: "shimmer", colors: ["black", "white"], band: 40, at: ["nan", 0])"#,
            #"ZStack { Slider(0.5, lineWidth: 4).linear(["ranges": [["-inf", "inf"]]]).padding(40).frame(width: 80, height: 20) }"#,
            #"Rect().frame(width: 80, height: 80).gradient(type: "wallpaper", colors: ["red", "blue"], pattern: "pattern", patternSize: ["inf", "inf"])"#,
            #"Rect().frame(width: 80, height: 80).gradient(type: "wallpaper", colors: ["red"], pattern: "pattern", patternSize: ["inf", 10])"#,
            #"Particles(engine: "spritekit", size: "nan").frame(width: 80, height: 80)"#,
            #"Particles(engine: "spritekit", size: "inf").frame(width: 80, height: 80)"#
        ] {
            let view = openPage(document: try LoomCompiler.compile(source, trust: .untrusted), theme: theme, frame: NSRect(x: 0, y: 0, width: 200, height: 120))
            window.contentView = view
            view.updateNow()
            CATransaction.flush()
        }
        window.contentView = nil
    }
}

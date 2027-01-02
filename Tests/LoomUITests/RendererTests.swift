import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomTools

final class RendererTests: XCTestCase {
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
        return try rendered(source, width: 400, height: 600, encoded: true)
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
        let window = makeWindow(frame: CGRect(x: 0, y: 0, width: 40, height: 40))
        defer { window.close() }
        window.backgroundColor = NSColor(srgbRed: 0, green: 1, blue: 0, alpha: 1)
        window.contentView?.wantsLayer = true
        let image = try XCTUnwrap(LoomHeadless.image(of: window))
        XCTAssertEqual(Array(try XCTUnwrap(image.dataProvider?.data as Data?).prefix(4)), [0, 255, 0, 255])
    }
    #endif

    func testTitledButtonsHaveTheDefaultLookAndTheirOwnModifiersWin() throws {
        let view = try openPage("""
        state off = true
        HStack {
            Button("Default") { }.id("default")
            Button("Styled") { }.background(.secondary).cornerRadius(2).id("styled")
            Button("Off") { }.disabled(off).id("off")
            Button { Text("Label") }.onTap { }.id("label")
        }
        """, width: 600, height: 100)
        XCTAssertTrue(try XCTUnwrap(view.runtime.pageSession).adoptFrames(view.runtime, placed: true))
        let plain = try XCTUnwrap(view.tree.descendant(id: "default"))
        XCTAssertEqual(plain.style.background, .token("accent"))
        XCTAssertEqual(plain.style.foreground, .token("accentText"))
        XCTAssertEqual(plain.style.cornerRadius, 8)
        XCTAssertEqual(plain.frame.height, ceil(plain.children[0].frame.height) + 12, accuracy: 1)
        XCTAssertEqual(plain.children.first?.style.lineLimit, 1)
        XCTAssertEqual(plain.style.opacity, 1)
        let styled = try XCTUnwrap(view.element(id: "styled"))
        XCTAssertNotEqual(styled.style.background, plain.style.background)
        XCTAssertEqual(styled.style.cornerRadius, 2)
        XCTAssertEqual(view.element(id: "off")?.style.opacity, 0.5)
        set(view, "off", .bool(false))
        XCTAssertEqual(view.element(id: "off")?.style.opacity, 1)
        XCTAssertNil(view.element(id: "label")?.style.background, "the label form draws only its label")
    }

    func testScrollingKeepsVisibleRowsComplete() throws {
        let view = try makeView()
        assertVisibleRowsComplete(view)
        let scroll = view.firstScroll()!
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
        let scroll = view.firstScroll()!
        for _ in 0..<60 {
            view.scroll(scroll, by: 300)
            pumpIdle(view)
        }
        XCTAssertLessThan(view.runtime.liveElements, 1200, "far rows are unrealized")
        XCTAssertLessThan(view.elements(where: { _ in true }, limit: 1200).count, 1200)
        func layers(_ root: CALayer) -> [CALayer] { [root] + (root.sublayers ?? []).flatMap(layers) }
        let root = try XCTUnwrap(view.layer), mounted = Set(layers(root))
        let before = view.metrics.createdLayers
        set(view, "selected", .int(Int(scroll.scrollOffset.y / 52) + 2))
        assertVisibleRowsComplete(view)
        XCTAssertLessThanOrEqual(view.metrics.createdLayers - before, 12)
        XCTAssertLessThanOrEqual(Set(layers(root)).subtracting(mounted).count, 12)
    }

    func testThemeSwitchRepaints() throws {
        let view = try makeView()
        view.replaceTheme(.dark)
        assertVisibleRowsComplete(view)
        XCTAssertEqual(view.renderer.root.backgroundColor, LoomTheme.dark.colors["background"])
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
        func mounted(_ root: CALayer) -> [CALayer] { [root] + (root.sublayers ?? []).flatMap(mounted) }
        let root = try XCTUnwrap(view.layer), attached = mounted(root)

        set(view, "hide", .bool(true))

        XCTAssertTrue(leaves.allSatisfy { view.element(id: $0.style.id)?.style.hidden == true })
        XCTAssertEqual(mounted(root), attached)
    }

    func testTapRunsAction() throws {
        let view = try makeView()
        let window = makeWindow(view)
        defer { window.close() }
        let frame = try XCTUnwrap(view.pageRect(id: "row0"))
        click(view, CGPoint(x: frame.midX, y: frame.midY))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "selected"), .int(0))
    }
}

final class PreviewTests: XCTestCase {
    func demo(_ path: String) throws -> Data {
        var url = URL(fileURLWithPath: #filePath)
        for _ in 0..<2 { url.deleteLastPathComponent() }
        return try Data(contentsOf: url.appendingPathComponent("Fixtures/demos/" + path))
    }

    func testOnlySourceOpens() throws {
        LoomCompilation.useInProcessCompiler()
        for name in ["contacts", "dashboard", "premium", "settings", "showcase", "todo"] {
            let source = try demo("\(name).loom")
            let binary = try LoomCompiler.compile(String(decoding: source, as: UTF8.self)).encoded()
            XCTAssertTrue(LoomFile.canOpen(fileName: "\(name).LOOM"))
            XCTAssertFalse(LoomFile.canOpen(fileName: "\(name).loomb"))
            XCTAssertThrowsError(try LoomFile.load(binary, fileName: "\(name).LOOMB"))
            XCTAssertThrowsError(try LoomFile.load(binary, fileName: "\(name).loom"))
            let view = openPage(document: try LoomFile.load(source, fileName: "\(name).loom"), theme: .light, frame: NSRect(x: 0, y: 0, width: 440, height: 720))
            view.updateNow()
            XCTAssertGreaterThan(view.metrics.liveLayers, 5, name)
        }
        XCTAssertFalse(LoomFile.canOpen(fileName: "a.html"))
    }
}

final class FocusTests: XCTestCase {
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
        let root = try XCTUnwrap(view.layer)
        let plain = try picture(of: root, view.bounds)
        key(48)
        XCTAssertEqual(try focused(), Int(button.node))
        XCTAssertNotEqual(try picture(of: root, view.bounds), plain)
        key(49)
        XCTAssertEqual(view.runtime.value(of: "n"), .int(1))
        key(48)
        XCTAssertEqual(try focused(), Int(toggle.node))
        key(36)
        XCTAssertEqual(view.runtime.value(of: "on"), .bool(true))
        key(48, shift: true)
        XCTAssertEqual(try focused(), Int(button.node))
        let withRing = try picture(of: root, view.bounds)
        key(48)
        XCTAssertNotEqual(try picture(of: root, view.bounds), withRing)
    }
}

final class ResolverTests: LoomUITestCase {
    let bundled = """
    state on = false
    VStack { Text("bundled"); Toggle(value: on) }
    """

    func tempDir() -> URL {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("loom-resolver-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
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
        resolver.exportDefault(id: "b", source: bundled)
        XCTAssertEqual(try String(contentsOf: dir.appendingPathComponent("b.default.loom"), encoding: .utf8), bundled)
    }
}

final class StructuralAnimationTests: XCTestCase {
    func testRemovedRowsFadeAndUnbind() throws {
        let view = try openPage("""
        state show = true
        VStack(spacing: 0) { Text("top"); if show { Rect().frame(width: 100, height: 40).fill(.accent); Text("gone") }; Text("bottom") }
        """, width: 300, height: 300)
        view.structuralAnimation = 0.2
        view.updateNow()
        let before = view.metrics.liveLayers
        set(view, "show", .bool(false))
        XCTAssertEqual(view.metrics.liveLayers, before - 2)
        let fading = (view.layer?.sublayers?.first?.sublayers ?? []).filter { $0.animation(forKey: "retire") != nil }
        XCTAssertEqual(fading.count, 2, "removed layers fade out instead of vanishing")
        set(view, "show", .bool(true))
        XCTAssertEqual(view.metrics.liveLayers, before)
    }

    private func structuralView(_ source: String) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 300)
        view.structuralAnimation = 0.2
        view.updateNow()
        return view
    }

    private func layer(_ view: LoomMacPageView, _ id: String) throws -> CALayer {
        try XCTUnwrap(view.attachmentLayers(id: id).first)
    }

    func testRowsBelowAnInsertionSlideLikeTableView() throws {
        let view = try structuralView("""
        state show = false
        VStack(spacing: 0) { if show { Rect().frame(width: 100, height: 40).fill(.accent) }; Rect().frame(width: 100, height: 40).fill(show ? .accent : .separator).id("below") }
        """)
        let l = try layer(view, "below")
        let start = l.position
        set(view, "show", .bool(true))
        let a = try XCTUnwrap(l.animation(forKey: "position") as? CABasicAnimation)
        XCTAssertEqual(a.duration, 0.2)
        XCTAssertEqual(a.timingFunction, CAMediaTimingFunction(name: .easeOut))
        XCTAssertEqual((a.fromValue as? NSValue)?.pointValue, start)
        XCTAssertNotEqual(l.position, start)
        XCTAssertNil(l.animation(forKey: "backgroundColor"), "structural updates move rows, they don't cross-fade colours")
    }

    func testCardGrowsWithItsRows() throws {
        let view = try structuralView("""
        state show = false
        VStack(spacing: 0) { VStack(spacing: 0) { Rect().frame(width: 100, height: 40); if show { Rect().frame(width: 100, height: 40) } }.background(.card).cornerRadius(10).clip().id("card") }
        """)
        let l = try layer(view, "card")
        set(view, "show", .bool(true))
        let a = try XCTUnwrap(l.animation(forKey: "bounds") as? CABasicAnimation)
        XCTAssertEqual((a.fromValue as? NSValue)?.rectValue.height, 40)
        XCTAssertEqual(l.bounds.height, 80)
    }

    func testFlatRowOpacityFollowsExplicitAnimationOnly() throws {
        let view = try structuralView("""
        state dim = false
        List {
            Text("Row").opacity(dim ? 0.25 : 1).onTap { withAnimation(0.3) { dim = !dim } }.id("row")
        }
        """)
        let row = try XCTUnwrap(view.element(id: "row"))
        let flat = try layer(view, "row")
        set(view, "dim", .bool(true))
        XCTAssertNil(flat.animation(forKey: "opacity"))
        XCTAssertEqual(flat.opacity, 0.25)
        view.runtime.perform(action: try XCTUnwrap(row.style.onTap), on: row)
        view.updateNow()
        XCTAssertEqual(flat.opacity, 1)
        XCTAssertEqual((flat.animation(forKey: "opacity") as? CABasicAnimation)?.duration, 0.3)
    }

    func testNestedOpacityCompositesTheGroupSeparatelyFromItsSibling() throws {
        let view = try structuralView("""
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
        let group = try layer(view, "group")
        XCTAssertEqual(group.opacity, 0.5)
        XCTAssertTrue(try layer(view, "front").superlayer === group)
        XCTAssertTrue(try layer(view, "back").superlayer === group)
        XCTAssertFalse(try layer(view, "sibling").superlayer === group)
    }

    func testFlattenedListRowsSlide() throws {
        let view = try structuralView("""
        state show = false
        List(spacing: 0) { if show { Text("new").frame(height: 40) }; Text("row").frame(height: 40).fillWidth().id("row") }
        """)
        let l = try layer(view, "row")
        set(view, "show", .bool(true))
        let a = try XCTUnwrap(l.animation(forKey: "position") as? CABasicAnimation)
        XCTAssertEqual(a.duration, 0.2)
    }

    func testNoAnimationWithoutStructuralAnimation() throws {
        let view = try rendered("""
        state show = false
        VStack(spacing: 0) { if show { Rect().frame(width: 100, height: 40) }; Rect().frame(width: 100, height: 40).fill(.accent).id("below") }
        """, width: 300, height: 300)
        let l = try layer(view, "below")
        set(view, "show", .bool(true))
        XCTAssertNil(l.animationKeys())
    }

    func testWithAnimationAnimatesEveryProperty() throws {
        let view = try structuralView("""
        state show = false
        VStack(spacing: 0) {
            Rect().frame(width: 40, height: 40).fill(.accent).onTap { withAnimation(0.3) { show = !show } }.id("button")
            if show { Rect().frame(width: 100, height: 40) }
            Rect().frame(width: 100, height: 40).opacity(show ? 0.5 : 1).fill(.accent).id("below")
        }
        """)
        let l = try layer(view, "below")
        let button = try XCTUnwrap(view.element(id: "button"))
        view.runtime.perform(action: try XCTUnwrap(button.style.onTap), on: button)
        view.updateNow()
        XCTAssertEqual((l.animation(forKey: "position") as? CABasicAnimation)?.duration, 0.3)
        XCTAssertEqual((l.animation(forKey: "opacity") as? CABasicAnimation)?.duration, 0.3)
    }
}

final class InsetTests: XCTestCase {
    func testScrollInsetsShiftContent() throws {
        let view = try rendered("ScrollView { VStack { Text(\"a\") }.id(\"stack\") }", width: 200, height: 200)
        XCTAssertEqual(view.pageRect(id: "stack")?.minY, 0)
        view.setScrollInsets(top: 50, bottom: 10)
        view.updateNow()
        let stack = try XCTUnwrap(view.pageRect(id: "stack"))
        XCTAssertEqual(stack.minY, 50)
        XCTAssertEqual(view.firstScroll()!.contentSize.height, stack.maxY + 10)
    }

    func testScrollInsetsReachANewRootScroll() throws {
        let view = try rendered("state loading = true\nif loading { ScrollView { Text(\"wait\") } } else { ScrollView { VStack { Text(\"a\") }.id(\"stack\") } }", width: 200, height: 200)
        view.setScrollInsets(top: 50, bottom: 10)
        set(view, "loading", .bool(false))
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertEqual(scroll.contentInsetTop, 50)
        XCTAssertEqual(view.pageRect(id: "stack")?.minY, 50)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }))
        view.updateNow()
        XCTAssertEqual(view.firstScroll()?.contentInsetTop, 50)
    }
}

final class DrawnTextBoxTests: XCTestCase {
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
        func bitmap(_ accent: CGColor) throws -> AnyObject {
            var theme = LoomTheme.light
            theme.colors["accent"] = accent
            let view = openPage(document: document, theme: theme, frame: NSRect(x: 0, y: 0, width: 200, height: 100))
            view.updateNow()
            let row = try XCTUnwrap(view.mountedLayer("a"))
            return try XCTUnwrap(row.contents) as AnyObject
        }
        let red = try bitmap(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        let green = try bitmap(CGColor(srgbRed: 0, green: 1, blue: 0, alpha: 1))
        XCTAssertFalse(red === green)
    }

    func testAnimatedDrawnBoxKeepsItsLayers() throws {
        let view = try make(animated: true)
        let box = try XCTUnwrap(view.element(id: "a"))
        XCTAssertNotNil(box.children.first?.renderObject as? TextLayer)
    }

    func testSolidBackgroundGridTextCellUsesASingleLayerAndRecolors() throws {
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
                    ZStack { Text(it.title).font(size: 28) }.fillWidth().fillHeight().background(it.premium ? "accent@0.1" : "clear").cornerRadius(10).transition("pop").id("c\\(it.id)")
                }
            }
        }
        """
        let view = try rendered(source, width: 220, height: 120, encoded: true)
        let solidElement = try XCTUnwrap(view.element(id: "c0"))
        let bareElement = try XCTUnwrap(view.element(id: "c1"))
        let solidElement2 = try XCTUnwrap(view.element(id: "c2"))
        let solid = try XCTUnwrap(solidElement.renderObject as? LoomLayer)
        let bare = try XCTUnwrap(bareElement.renderObject as? LoomLayer)
        let solid2 = try XCTUnwrap(solidElement2.renderObject as? LoomLayer)
        XCTAssertEqual(solid.cornerRadius, 10)
        XCTAssertNotNil(solid.backgroundColor)
        XCTAssertNil(solidElement.children.first?.renderObject)
        XCTAssertNil(bare.backgroundColor)
        XCTAssertTrue(solid.shownContents === solid2.shownContents)
        XCTAssertNotNil(bare.shownContents)

        let lightBg = try XCTUnwrap(solid.backgroundColor)
        var dark = LoomTheme.dark
        dark.colors["accent"] = CGColor(srgbRed: 0.9, green: 0.2, blue: 0.3, alpha: 1)
        view.update(context: LoomUIContext(theme: dark, localize: { $0 }))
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
            let layer = try XCTUnwrap(view.mountedLayer(id))
            let path = try XCTUnwrap(layer.shadowPath)
            XCTAssertFalse(path.contains(CGPoint(x: 1, y: 1)), id)
            XCTAssertEqual(path.contains(CGPoint(x: 1, y: 39)), !roundsBottom, id)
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
}

final class ExtremeNumberTests: XCTestCase {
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
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 200, height: 120))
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
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 200, height: 120))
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

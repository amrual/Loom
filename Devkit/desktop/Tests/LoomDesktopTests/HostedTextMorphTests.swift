@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomNavigation
@testable import LoomCore
@_spi(LoomDesktop) import LoomUI
import XCTest

final class HostedTextMorphTests: DesktopStageTextTestCase {
    private let size = CGSize(width: 320, height: 520), registry = LoomHostText(limit: 16, keepsTextForRegistration: true)
    private let red = LoomColor(red: 1, green: 0, blue: 0, alpha: 1)
    private var view: LoomView?, revision = 0

    private var shown: (window: LoomViewWindow, stage: DesktopStage)?

    private func mount() throws {
        let window = LoomViewWindow(size: size)
        window.root.addSubview(try XCTUnwrap(view))
        let stage = try DesktopStage(window, title: "Morph")
        stage.show()
        stage.arrange(in: size, scale: 1, time: 0)
        shown = (window, stage)
    }

    private func press(_ p: CGPoint, to end: CGPoint? = nil, clicks: UInt32 = 1) {
        mouse(1, Float(p.x), Float(p.y), 0, clicks, 0)
        if let end { mouse(0, Float(end.x), Float(end.y), 1, 1, 0) }
        mouse(2, Float((end ?? p).x), Float((end ?? p).y), 0, clicks, 0)
    }

    override func tearDown() {
        (view, shown) = (nil, nil)
        LoomView.makeSurface = nil
        super.tearDown()
    }

    private func label(_ text: String, size: CGFloat = 20) -> LoomCoreTextBackend.Label { LoomCoreTextBackend.Label(text, font: .systemFont(ofSize: size), color: .black) }

    private func layout(_ text: String, size: CGFloat = 20, width: CGFloat = 1000, lineLimit: Int? = nil) throws -> LoomHostTextLayout {
        try XCTUnwrap(label(text, size: size).layout(width: width, lineLimit: lineLimit)).withFixedColors()
    }

    private func spans(_ layout: LoomHostTextLayout) -> Value {
        revision += 1
        let id = "chat/message.v\(revision)"
        return LoomHostText.spans(id: id, generation: registry.register(id, layout), text: layout.string as String)
    }

    private func open(_ layout: LoomHostTextLayout, _ modifiers: String = "") throws -> Screen {
        let source = "state text = nil\nVStack(spacing: 0, alignment: .leading) { Text(spans: text).contentTransition(\"textMorph\")\(modifiers).id(\"text\"); Spacer() }.fillWidth().fillHeight()"
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["text": spans(layout)],
                            frame: CGRect(origin: .zero, size: size), trust: .app, hostTextRegistry: registry)
        self.view = view
        let screen = try XCTUnwrap(view.surface as? Screen)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertNotNil(screen.type.hosted(try XCTUnwrap(view.element(id: "text"))))
        return screen
    }

    private func change(_ screen: Screen, to layout: LoomHostTextLayout, at time: Double) {
        view?.runtime.set("text", spans(layout))
        screen.frame(size, scale: 1, time: time)
        XCTAssertTrue(screen.drawsRustPage, screen.fallbackReason ?? "")
        XCTAssertEqual(view?.element(id: "text").flatMap { screen.type.hosted($0) }?.text, layout.string as String)
    }

    private func words(_ count: Int, _ word: String = "word") -> String { (0..<count).map { "\(word)\($0)" }.joined(separator: " ") }

    func testThePointerOverATextOfTheAppAsksForNoWord() throws {
        let screen = try open(layout("hello brave world"), ".selectable()"), view = try XCTUnwrap(self.view), place = view.rect(of: try XCTUnwrap(view.element(id: "text")))
        view.nativeParagraphText = label("hello brave world")
        try mount()
        var words = 0, looks = 0
        view.setPointerCursor { point in
            looks += 1
            return view.concealsSpoiler(at: point) || view.nativeParagraphLink(at: point) != nil ? "pointingHand" : nil
        }
        LoomAccessibilityRole.crossing = { _, sent in if sent.contains("markText") { words += 1 } }
        defer { LoomAccessibilityRole.crossing = nil }
        for step in 1...6 {
            let p = CGPoint(x: place.minX + place.width * CGFloat(step) / 7, y: place.midY)
            mouse(0, Float(p.x), Float(p.y), 0, 1, 0)
            screen.followCursor(p, scrolling: true)
        }
        XCTAssertGreaterThan(looks, 5)
        XCTAssertEqual(words, 0)
        XCTAssertEqual(view.nativeParagraphWordRange(at: CGPoint(x: place.midX, y: place.midY)), NSRange(location: 6, length: 5))
        XCTAssertEqual(words, 1)
    }

    func testASelectedHostTextAsksItsBoxesOnlyForAnotherSelectionOrLayout() throws {
        let screen = try Screen(document: LoomCompiler.compile("Text(spans: [[\"text\": \"hello world\"]]).selectable()"), title: "", size: size, state: [:])
        var asked: [NSRange] = []
        func laid() throws -> HostedText {
            let text = HostedText(try layout("hello world"), generation: 1, palette: screen.painter.palette), frames = text.frames
            text.frames = { asked.append($0); return frames($0) }
            return text
        }
        var hosted = try laid()
        screen.type.hostedText = { _ in hosted }
        func pass(_ time: Double) { XCTAssertNil(screen.updateHostedPage(size, scale: 1, time: time)) }
        pass(1)
        XCTAssertEqual(asked, [])
        let words = try XCTUnwrap(screen.runtime.root)
        func select(_ range: Range<Int>) throws {
            screen.painter.selection = try XCTUnwrap(screen.hostedPage?.select(words, at: .zero, TextSelection.set, range)?.text)
            asked = []
        }
        try select(0..<5)
        (2...5).forEach { pass(Double($0)) }
        XCTAssertEqual(asked, [NSRange(location: 0, length: 5)])
        try select(6..<11)
        (6...7).forEach { pass(Double($0)) }
        XCTAssertEqual(asked, [NSRange(location: 6, length: 5)])
        hosted = try laid()
        (8...9).forEach { pass(Double($0)) }
        XCTAssertEqual(asked.dropFirst(), [NSRange(location: 6, length: 5)])
    }

    #if os(Linux) || os(Windows)
    func testOnlyRegisteredTextUsesTheAppLayout() throws {
        let document = try LoomCompiler.compile("state text = []\nScrollView { VStack { Text(spans: text); Spacer().frame(height: 600) } }")
        let hint = try XCTUnwrap(LoomCoreTextBackend.Label("Reply", font: .systemFont(ofSize: 24), color: red).layout(width: 200)).withFixedColors()
        let text = LoomHostText.spans(id: "hint", generation: 0, text: "Reply")
        registry.register("other", hint)
        func draw(_ retained: Bool, _ theme: LoomTheme, _ scale: Double) throws -> Data {
            if retained { registry.unregister("hint") } else { registry.register("hint", hint) }
            view = LoomView(document: document, context: LoomUIContext(theme: theme, localize: { $0 }), initialState: ["text": text],
                                frame: CGRect(origin: .zero, size: size), trust: .app, hostTextRegistry: registry)
            let screen = try XCTUnwrap(view?.surface as? Screen)
            func frame() throws -> Data { try captureData(size, scale) { screen.frame(self.size, scale: $0, time: 1) } }
            if retained {
                let missing = try frame()
                XCTAssertTrue(screen.drawsRustPage)
                registry.register("hint", hint)
                let registered = try frame()
                XCTAssertNotEqual(missing, registered)
                return registered
            }
            return try frame()
        }
        for (theme, scale) in [(LoomTheme.light, 1.0), (.dark, 1.0), (.light, 1.5), (.dark, 1.5)] {
            XCTAssertEqual(try draw(false, theme, scale), try draw(true, theme, scale))
        }
    }

    private func capture(_ screen: Screen, scale: Double, retained: Bool) throws -> Data {
        var prime = retained
        return try captureData(size, scale) { scale in
            if prime {
                prime = false
                screen.frame(self.size, scale: scale, time: 1)
            }
            screen.frame(self.size, scale: scale, time: 1)
        }
    }

    func testRetainedHostedTextsMatchFreshPages() throws {
        let gray = LoomColor(red: 0.5, green: 0.5, blue: 0.5), pale = LoomColor(red: 1, green: 0.85, blue: 0.85)
        let layouts: [LoomHostTextLayout] = [
            try XCTUnwrap(LoomCoreTextBackend.Label("12:34", font: .systemFont(ofSize: 11)).layout(width: 100)).withFixedColors(),
            try XCTUnwrap(LoomCoreTextBackend.Label("Today", font: .systemFont(ofSize: 13), color: gray).layout(width: 100)).withFixedColors(),
            try XCTUnwrap(LoomCoreTextBackend.Label(spans: [.init("Alice", font: .systemFont(ofSize: 15, weight: .bold), color: red), .init(" hello", font: .systemFont(ofSize: 15))]).layout(width: 200)).withFixedColors(),
            try XCTUnwrap(LoomCoreTextBackend.Label("First line wraps onto second", font: .systemFont(ofSize: 14)).layout(width: 110)).withFixedColors(),
            try XCTUnwrap(LoomCoreTextBackend.Label("שלום עולם", font: .systemFont(ofSize: 15)).layout(width: 200)).withFixedColors(),
            try XCTUnwrap(LoomCoreTextBackend.Label("Marked", font: .systemFont(ofSize: 14)).layout(width: 120)).withFixedColors()
                .withFills([(CGRect(x: 2, y: 12, width: 32, height: 3), red)], backgroundFills: [(CGRect(x: 0, y: 0, width: 58, height: 18), pale)]),
        ]
        let items = layouts.map { spans($0) }
        let document = try LoomCompiler.compile("state items = []\nScrollView { VStack(spacing: 4, alignment: .leading) { for s in items { Text(spans: s) } Spacer().frame(height: 600) }.padding(8) }.background(\"background\")")
        func makeScreen(_ theme: LoomTheme) throws -> Screen {
            view = LoomView(document: document, context: LoomUIContext(theme: theme, localize: { $0 }), initialState: ["items": .list(items)],
                            frame: CGRect(origin: .zero, size: size), trust: .app, hostTextRegistry: registry)
            return try XCTUnwrap(view?.surface as? Screen)
        }
        func draw(_ retained: Bool, _ theme: LoomTheme, _ scale: Double) throws -> Data {
            let screen = try makeScreen(theme)
            let data = try capture(screen, scale: scale, retained: retained)
            XCTAssertTrue(screen.drawsRustPage, "\(theme.isDark) \(scale) \(screen.fallbackReason ?? "")")
            return data
        }
        for theme in [LoomTheme.light, .dark] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                XCTAssertEqual(try draw(false, theme, scale), try draw(true, theme, scale), "\(theme.isDark) \(scale)")
            }
        }
        let firstId = try XCTUnwrap(LoomHostText.id(items[0]))
        let updated = try layout("Updated", size: 12)
        let initial = try draw(false, .dark, 2)
        let liveScreen = try makeScreen(.dark)
        var first = true
        let replaced = try captureData(size, 2) { scale in
            if first {
                first = false
                liveScreen.frame(self.size, scale: scale, time: 1)
                self.registry.register(firstId, updated)
            }
            liveScreen.frame(self.size, scale: scale, time: 2)
        }
        XCTAssertTrue(liveScreen.drawsRustPage)
        XCTAssertNotEqual(initial, replaced)
        XCTAssertEqual(replaced, try draw(false, .dark, 2))
    }

    func testRustDrawsLinksSpoilersEmojiAndPlainFallbacks() throws {
        let f = LoomFont.systemFont(ofSize: 15), gray = LoomColor(red: 0.5, green: 0.5, blue: 0.5), blue = LoomColor(red: 0, green: 0.3, blue: 1, alpha: 1)
        let doc = try LoomCompiler.compile("state text = []\nScrollView { VStack(alignment: .leading) { Text(spans: text).selectable().contentTransition(\"textMorph\").id(\"t\").onTextAction { emit(\"act\", phase, id) }; Spacer().frame(height: 600) }.padding(8) }.background(\"background\").onLink { emit(\"link\", url) }")
        var emits: [String] = []
        func show(_ item: LoomHostTextLayout, retained: Bool = true) throws -> (Data, Screen) {
            emits = []
            let v = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["text": spans(item)], frame: CGRect(origin: .zero, size: size), trust: .app, hostTextRegistry: registry)
            v.onEmit = { emits.append(([$0] + $1.map(\.text)).joined(separator: " ")) }
            view = v
            let s = try XCTUnwrap(v.surface as? Screen)
            let data = try capture(s, scale: 1, retained: retained)
            XCTAssertTrue(s.drawsRustPage, s.fallbackReason ?? "")
            try mount()
            return (data, s)
        }
        let linked = try XCTUnwrap(LoomCoreTextBackend.Label(spans: [.init("Open ", font: f, color: .black), .init("link", font: f, color: blue, underline: true)]).layout(width: 200)).withLinks([(NSRange(location: 5, length: 4), "https://t.me")], paletteIdentity: 0).withFixedColors()
        let (linkFresh, freshScreen) = try show(linked, retained: false)
        let o = freshScreen.window(try XCTUnwrap(view?.element(id: "t"))).apply(.zero)
        let (linkRetained, linkScreen) = try show(linked)
        XCTAssertEqual(linkRetained, linkFresh)
        let lf = try XCTUnwrap(linked.embeddedRect(for: NSRange(location: 5, length: 4)))
        let lp = CGPoint(x: o.x + lf.midX, y: o.y + lf.midY)
        press(lp)
        XCTAssertTrue(emits.contains("link https://t.me"), "\(emits)")
        let acted = try layout("Tap").withActions([LoomHostTextAction(rect: CGRect(x: 0, y: 0, width: 60, height: 24), id: "go")])
        let actFresh = try show(acted, retained: false).0
        let (actRetained, actScreen) = try show(acted)
        XCTAssertEqual(actRetained, actFresh)
        let ap = CGPoint(x: o.x + 10, y: o.y + 10)
        press(ap)
        XCTAssertTrue(emits.contains("act tap go"), "\(emits)")
        func reds(_ data: Data) throws -> Int {
            let p = try XCTUnwrap(TestPNG.decode(data))
            return stride(from: 0, to: p.rgba.count, by: 4).filter { p.rgba[$0] > 200 && p.rgba[$0 + 1] < 80 && p.rgba[$0 + 2] < 80 }.count
        }
        let spBase = try XCTUnwrap(LoomCoreTextBackend.Label(spans: [.init("Hi ", font: f, color: .black), .init("SECRET", font: f, color: red)]).layout(width: 200)).withFixedColors()
        let spBox = try XCTUnwrap(spBase.embeddedRect(for: NSRange(location: 3, length: 6))), spMid = CGPoint(x: o.x + spBox.midX, y: o.y + spBox.midY)
        for spColor in [gray as LoomColor?, nil] {
            let (spData, spScreen) = try show(spBase.withSpoilers([(NSRange(location: 3, length: 6), spBox)], color: spColor))
            let pic = try XCTUnwrap(TestPNG.decode(spData))
            XCTAssertEqual(try reds(spData), 0)
            XCTAssertTrue((Int(o.x)..<Int(o.x + spBox.minX)).contains { x in (Int(o.y)..<Int(o.y + spBase.size.height)).contains { isDark(pic.rgb(x, $0)) } })
            let marked = (Int(o.x + spBox.minX)..<Int(o.x + spBox.maxX)).reduce(0) { n, x in n + (Int(o.y + spBox.minY)..<Int(o.y + spBox.maxY)).filter { pic.rgb(x, $0).r < 245 }.count }
            XCTAssertGreaterThan(marked, 0)
            XCTAssertLessThan(marked, Int(spBox.width * spBox.height) / 2)
            if spColor != nil {
                press(spMid)
                XCTAssertGreaterThan(try reds(try captureData(size, 1) { spScreen.frame(self.size, scale: $0, time: 2) }), 0)
                XCTAssertTrue(spScreen.drawsRustPage)
            }
        }
        var gap = LoomCoreTextBackend.Label.Span("\u{FFFC}", font: f)
        gap.spacer = LoomTextSpacer(width: 24, ascent: 14, descent: 4)
        let emBase = try XCTUnwrap(LoomCoreTextBackend.Label(spans: [.init("A", font: f, color: .black), gap, .init("B", font: f, color: .black)]).layout(width: 200)).withFixedColors()
        let emBox = try XCTUnwrap(emBase.embeddedRect(for: NSRange(location: 1, length: 1)))
        let emPic = try XCTUnwrap(TestPNG.decode(try show(emBase.withEmojis([(NSRange(location: 1, length: 1), "1", emBox)])).0))
        XCTAssertTrue((Int(o.x)..<Int(o.x + emBox.minX)).contains { x in (Int(o.y)..<Int(o.y + emBase.size.height)).contains { isDark(emPic.rgb(x, $0)) } })
        XCTAssertTrue((Int(o.x + emBox.maxX)..<Int(o.x + emBase.size.width)).contains { x in (Int(o.y)..<Int(o.y + emBase.size.height)).contains { isDark(emPic.rgb(x, $0)) } })
        XCTAssertFalse((Int(o.x + emBox.minX) + 4..<Int(o.x + emBox.maxX) - 4).contains { x in (Int(o.y)..<Int(o.y + emBase.size.height)).contains { isDark(emPic.rgb(x, $0)) } })
        let world = try layout("world"), worldFresh = try show(world, retained: false).0, base = try layout("hello")
        let mid = CGPoint(x: o.x + base.size.width / 2, y: o.y + base.size.height / 2)
        let (plainPng, screen) = try show(base)
        press(mid, clicks: 2)
        XCTAssertEqual(screen.selectedText, "hello")
        let rustSelected = try captureData(size, 1) { screen.frame(self.size, scale: $0, time: 2) }
        XCTAssertNotEqual(rustSelected, plainPng)
        XCTAssertTrue(screen.drawsRustPage)
        view?.runtime.set("text", spans(world))
        XCTAssertEqual(try captureData(size, 1) { screen.frame(self.size, scale: $0, time: 2.05) }, worldFresh)
        XCTAssertNil(screen.selectedText)
        XCTAssertTrue(screen.drawsRustPage)
        XCTAssertGreaterThan(try reds(show(base.withHighlight([CGRect(x: 0, y: 0, width: 20, height: 16)], color: red)).0), 50)
    }

    func testRustDrawsHostTextSelection() throws {
        let reg = LoomHostText(limit: 32, keepsTextForRegistration: true), o = CGPoint(x: 8, y: 8)
        let doc = try LoomCompiler.compile("state text = []\nScrollView { Text(spans: text).selectable().padding(8) }.frame(width: 320, height: 220).background(\"background\")")
        let one = try layout("hello selectable world", width: 240)
        let many = try layout("First selectable line wraps cleanly onto a second line for marking", width: 150)
        XCTAssertGreaterThan(many.lines.count, 1)
        func run(_ item: LoomHostTextLayout, _ multi: Bool, _ theme: LoomTheme, _ scale: Double, _ active: Bool) throws -> (plain: Data, selected: Data, cleared: Data) {
            let id = multi ? "sel/many" : "sel/one"
            let sp = LoomHostText.spans(id: id, generation: reg.register(id, item), text: item.string as String)
            let v = LoomView(document: doc, context: LoomUIContext(theme: theme, localize: { $0 }), initialState: ["text": sp], frame: CGRect(origin: .zero, size: size), trust: .app, hostTextRegistry: reg)
            view = v
            let s = try XCTUnwrap(v.surface as? Screen)
            s.painter.keyWindow = { active }
            let plain = try captureData(size, scale) { s.frame(self.size, scale: $0, time: 1) }
            try mount()
            if multi {
                let a = CGPoint(x: o.x + 12, y: o.y + 8), b = CGPoint(x: o.x + 90, y: o.y + item.size.height - 6)
                press(a, to: b)
            } else {
                let p = CGPoint(x: o.x + 20, y: o.y + item.size.height / 2)
                press(p, clicks: 2)
            }
            XCTAssertFalse((s.selectedText ?? "").isEmpty)
            let selected = try captureData(size, scale) { s.frame(self.size, scale: $0, time: 2) }
            XCTAssertTrue(s.drawsRustPage, s.fallbackReason ?? "")
            press(CGPoint(x: 300, y: 200))
            let cleared = try captureData(size, scale) { s.frame(self.size, scale: $0, time: 3) }
            return (plain, selected, cleared)
        }
        for (item, multi) in [(one, false), (many, true)] {
            for theme in [LoomTheme.light, .dark] {
                for scale in [1.0, 1.5] {
                    let key = try run(item, multi, theme, scale, true), off = try run(item, multi, theme, scale, false)
                    XCTAssertNotEqual(key.selected, key.plain)
                    XCTAssertNotEqual(off.selected, off.plain)
                    XCTAssertNotEqual(key.selected, off.selected)
                    XCTAssertEqual(key.cleared, key.plain)
                    let kp = try XCTUnwrap(TestPNG.decode(key.selected)), pp = try XCTUnwrap(TestPNG.decode(key.plain)), op = try XCTUnwrap(TestPNG.decode(off.selected))
                    var tinted = 0, gray = 0
                    for y in Int(o.y * scale)..<Int((o.y + item.size.height) * scale) {
                        for x in Int(o.x * scale)..<Int((o.x + item.size.width) * scale) {
                            let c = kp.rgb(x, y), p = pp.rgb(x, y), g = op.rgb(x, y)
                            if c != p && c.b > c.r + 10 { tinted += 1 }
                            if g != p && abs(g.r - g.g) <= 2 && abs(g.g - g.b) <= 2 { gray += 1 }
                        }
                    }
                    XCTAssertGreaterThan(tinted, multi ? 80 : 30)
                    XCTAssertGreaterThan(gray, multi ? 80 : 30)
                }
            }
        }
    }

    func testLazyListDeliversAllVisibleHostTextsAndRests() throws {
        let reg = LoomHostText(limit: 128, keepsTextForRegistration: true), window = TestRenderWindow()
        let doc = try LoomCompiler.compile("state rows = []\nScrollView { List(spacing: 2) { for row in rows key row.id { Text(spans: row.text) } } }.frame(width: 320, height: 520).background(\"background\")")
        let rows: [Value] = try (0..<60).map { i in
            let tall = i == 0 || i % 7 == 0
            let item = try layout(tall ? "Row \(i) " + words(18, "tall") : "Row \(i)", size: tall ? 18 : 10, width: 300)
            let id = "lazy/row.\(i)"
            return .record(["id": .int(i), "text": LoomHostText.spans(id: id, generation: reg.register(id, item), text: tall ? "x" : "x\nx\nx\nx")])
        }
        func draw(_ retained: Bool) throws -> (Data, Screen) {
            let v = LoomView(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["rows": .list(rows)], frame: CGRect(origin: .zero, size: size), trust: .app, hostTextRegistry: reg)
            view = v
            let s = try XCTUnwrap(v.surface as? Screen)
            let data = try window.perform { try self.capture(s, scale: 1, retained: retained) }
            XCTAssertTrue(s.drawsRustPage, s.fallbackReason ?? "")
            return (data, s)
        }
        let (freshPng, _) = try draw(false)
        let (retainedPng, screen) = try draw(true)
        XCTAssertEqual(retainedPng, freshPng)
        window.redraws = 0
        _ = try window.perform { try captureData(size, 1) { screen.frame(self.size, scale: $0, time: 2) } }
        XCTAssertEqual(window.redraws, 0)
        XCTAssertTrue(screen.drawsRustPage)
    }
    #endif

    func testBoxesThatTheMacDoesNotSplitChangeAtOnce() throws {
        let first = NSRange(location: 0, length: 2), box = CGRect(x: 0, y: 0, width: 20, height: 20), old = try layout("at nine"), new = try layout("at about nine")
        for (from, to) in [(old.withSpoilers([(first, box)], color: .black), new), (old, new.withSpoilers([(first, box)], color: .black)), (old, new.withEmojis([(first, "1", box)]))] {
            let screen = try open(from)
            change(screen, to: to, at: 1)
        }
        let lines = try XCTUnwrap(label("at nine").hostLayout(lines: old.lines, origins: old.origins, size: old.size, lineHeight: old.lineHeight, paletteIdentity: 0, lineFills: [[(box, red)]]))
        XCTAssertEqual([old, lines, old.withHighlight([box], color: red), old.withFills([(box, red)])].map(\.splitsLetters), [true, false, false, true])
    }

    private func isDark(_ color: (r: Int, g: Int, b: Int)) -> Bool { color.r < 100 && color.g < 100 && color.b < 100 }
}

@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class HostTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }
    private let point = CGPoint(x: 50, y: 50)

    private func geometryWidths(_ screen: Screen, _ frames: () -> Void) -> [Int] {
        screen.clock.uptime = { 0 }
        var widths: [Int] = []
        screen.hear { _, args in if let width = args.first?.asInt { widths.append(width) } }
        frames()
        return widths
    }

    func testControlClickUsesThePlatformContextMenuGesture() throws {
        let screen = try open("""
        Rect().fillWidth().fillHeight()
            .onTap { emit("tap", contains(modifiers, "ctrl")) }
            .onMenu { emit("menu") }
        """)
        screen.click(point)
        screen.click(point, modifiers: 2)
        screen.click(point, button: 1, modifiers: 2)
        XCTAssertEqual(events, ["tap false", LoomSystem.current == .mac ? "menu" : "tap true", "menu"])
    }

    func testThemeSwitchReusesPlainTextLayoutAndPreservesSpanColors() throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("""
        VStack {
            Text("Hello 👋").id("plain")
            Text(spans: [["text": "one", "color": "red"], ["text": "two"]]).id("rich")
        }.font(size: 16).lineHeight(1.25).color(.accent)
        """))
        var plain: Element?, rich: Element?
        runtime.root.forEachDescendant {
            if $0.style.id == "plain" { plain = $0 }
            if $0.style.id == "rich" { rich = $0 }
        }
        let label = try XCTUnwrap(plain), formatted = try XCTUnwrap(rich)
        let type = try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil))
        let day = type.content(label)
        let block = type.block(label, content: day, width: 120)
        XCTAssertEqual(day.tint, type.palette.colors["accent"])
        XCTAssertEqual(block.height, 20)

        type.palette = try Palette(file: nil, name: "Night")
        let night = type.content(label)
        XCTAssertEqual(night.tint, type.palette.colors["accent"])
        XCTAssertNotEqual(night.tint, day.tint)
        XCTAssertTrue(block === type.block(label, content: night, width: 120))
        XCTAssertFalse(block === type.block(label, content: night, width: 60))
        let runs = type.content(formatted)
        XCTAssertNil(runs.tint)
        XCTAssertEqual(runs.spans.map(\.ink), [try XCTUnwrap(type.palette.colors["red"]), try XCTUnwrap(night.tint)])
        XCTAssertEqual(runs.lineHeight, 20)
    }

    func testRichTextRunBoundariesPreserveMarkByteOffsets() throws {
        let pieces = ["🎉e", "\u{301}🪁", "中"]
        let spans = Value.list([.record(["text": .string(pieces[0])]),
                                .record(["text": .string(pieces[1]), "link": .string("target")]),
                                .record(["text": .string(pieces[2]), "italic": .bool(true)])])
        let document = try LoomCompiler.compile("state runs = []; VStack { Text(spans: runs) }")
        let runtime = LoomTestPage(document: document, initialState: ["runs": spans])
        var label: Element?
        runtime.root.forEachDescendant { if $0.kind == .text { label = $0 } }
        let type = try Typesetter(palette: Palette(file: nil, name: "Day"), images: Images(icons: nil, media: nil))
        let content = type.content(try XCTUnwrap(label))
        XCTAssertEqual(content.spans.map { Array($0.text.utf8) }, pieces.map { Array($0.utf8) })
        XCTAssertEqual(content.marks.count, 1)
        let mark = try XCTUnwrap(content.marks.first)
        XCTAssertEqual(mark.link, "target")
        XCTAssertEqual(mark.start..<mark.end, 5..<11)
    }

    func testSourcesFeedTheirState() throws {
        let screen = try make("""
        import time
        state now = 0 from time.now(1000)
        Rect().fillWidth().fillHeight().onTap { emit("now", now > 0) }
        """)
        var value = ""
        screen.emitted = { value = $0 + " " + ($1.first?.text ?? ""); return true }
        screen.frame(size, scale: 1, time: 0)
        screen.click(point)
        XCTAssertEqual(value, "now true")
    }

    func testTheDocumentStartsWithTheDirection() throws {
        for rightToLeft in [false, true] {
            let screen = try open("""
            VStack { Rect().onAppear { emit("appeared", env.rtl) }.onChange(of: env.rtl) { emit("changed", env.rtl) } }
            """, rightToLeft: rightToLeft)
            XCTAssertEqual(events, ["appeared \(rightToLeft)"])
        }
    }

    func testAnEmbeddedScreenTakesThePress() throws {
        let window = try make("Media(\"screen:child\").fillWidth().fillHeight()"), child = try make("Rect().fillWidth().fillHeight().onTap { emit(\"tap\") }")
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        window.click(point)
        XCTAssertEqual(events, ["tap"])
    }

    func testDocumentTokensFollowTheirStateAndTheTheme() throws {
        let screen = try open("""
        meta background = "card"
        meta tokens = ["card": "accent"]
        meta tokensState = "t"
        state t = ["card": "#ff0000"]
        Rect().fillWidth().fillHeight().onTap { t = ["card": "text"] }
        """)
        XCTAssertEqual(screen.background, Ink(rgb: 0xff0000))
        screen.click(point)
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(screen.ink("card"), Ink(rgb: 0x000000))
        screen.wear(try Palette(file: nil, name: "Night"))
        XCTAssertEqual(screen.ink("card"), Ink(rgb: 0xffffff))
        XCTAssertEqual(screen.background, Ink(rgb: 0xffffff))
    }

    func testTheFocusedCellOfACodeIsFramed() throws {
        func shot(_ steps: String...) throws -> Data {
            let screen = try make("state code = \"123\"\nVStack { CodeField(count: 4, code: $code) }", size: CGSize(width: 220, height: 40))
            return try pictureData(screen, steps)
        }
        let cells = try [35, 85, 135, 185].map { try shot("--click", "\($0),20") }
        XCTAssertEqual(Set(cells).count, 4)
        XCTAssertEqual(try shot("--click", "185,20", "--key", "left"), cells[2])
    }

    func testTheSecondButtonKeepsASliderDragInAnEmbeddedScreen() throws {
        for second in [CGPoint(x: 100, y: 20), CGPoint(x: 100, y: 70)] {
            let window = try make("VStack(spacing: 0) { Rect().frame(width: 200, height: 40); Media(\"screen:child\").frame(width: 200, height: 60) }")
            let child = try make("""
            state volume = 0
            Slider(value: $volume, min: 0, max: 4, step: 1).frame(width: 200, height: 60)
                .onChange { emit("changed", newValue) }
            """)
            var changes: [String] = []
            child.hear { _, args in changes.append(contentsOf: args.map(\.text)) }
            window.embedded = { $0 == "screen:child" ? child : nil }
            window.frame(size, scale: 1, time: 0)
            let end = CGPoint(x: 150, y: 70)
            window.down(CGPoint(x: 8, y: 70), button: 0, clicks: 1, modifiers: 0)
            window.click(second, button: 1)
            window.move(end, held: true)
            window.up(end, button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(changes, ["0.16", "3"])
        }
    }

    func testOpeningAnEditMenuOverUndoDoesNotUndoTheEdit() throws {
        let screen = try open("TextField(\"Name\").id(\"input\").frame(width: 240, height: 240)", size: CGSize(width: 240, height: 240))
        XCTAssertTrue(screen.focus(on: "input"))
        screen.type("a")
        let point = CGPoint(x: 120, y: 48)
        screen.down(point, button: 1, clicks: 1, modifiers: 0)
        XCTAssertEqual(screen.openMenu?.command(at: point), .undo)
        screen.up(point, button: 1, clicks: 1, modifiers: 0)
        XCTAssertEqual(screen.text("input"), "a")
        XCTAssertNotNil(screen.openMenu)
        screen.click(point)
        XCTAssertEqual(screen.text("input"), "")
        XCTAssertNil(screen.openMenu)
    }

    func testArrowsStepThroughTheEnabledEditCommandsAndReturnRunsOne() throws {
        let screen = try open("TextField(\"Name\").id(\"input\").frame(width: 240, height: 240)", size: CGSize(width: 240, height: 240))
        XCTAssertTrue(screen.focus(on: "input"))
        screen.type("a")
        screen.down(CGPoint(x: 120, y: 48), button: 1, clicks: 1, modifiers: 0)
        for (key, command) in [("up", LoomEditCommand.selectAll), ("down", .undo), ("down", .paste), ("space", .paste), ("up", .undo)] {
            screen.key(key, modifiers: 0)
            XCTAssertEqual(screen.openMenu?.selected, command)
        }
        screen.key("enter", modifiers: 0)
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(screen.text("input"), "")
        screen.down(CGPoint(x: 120, y: 48), button: 1, clicks: 1, modifiers: 0)
        XCTAssertNotNil(screen.openMenu)
        screen.key("escape", modifiers: 0)
        XCTAssertNil(screen.openMenu)
        XCTAssertTrue(screen.editing)
    }

    func testTypingWithAnOpenEditMenuSelectsACommandAndLeavesTheTextAlone() throws {
        let size = CGSize(width: 240, height: 240)
        let screen = try make("TextField(\"Name\").id(\"input\").frame(width: 240, height: 240)")
        var session: UInt32 = 0
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "input"))
        session = screen.editorSession ?? 0
        screen.type("word")
        screen.frame(size, scale: 1, time: 0)
        func type(_ text: String, at time: Double) {
            screen.frame(size, scale: 1, time: time)
            screen.edit(0, session: session, range: nil, text: text, selected: nil)
        }
        func openMenu() {
            let letter = CGPoint(x: screen.caret(session, 1..<1)?.minX ?? 0, y: screen.caret(session, 1..<1)?.midY ?? 0)
            screen.click(CGPoint(x: letter.x - 2, y: letter.y), button: 1)
        }
        openMenu()
        for (index, step) in [("p", LoomEditCommand.paste), ("c", .paste), ("se", .selectAll), ("lect a", .selectAll), (" ", .selectAll), (".", .selectAll)].enumerated() {
            type(step.0, at: 1 + Double(index))
            XCTAssertEqual(screen.openMenu?.selected, step.1, step.0)
        }
        screen.key("space", modifiers: 0)
        XCTAssertNotNil(screen.openMenu)
        XCTAssertEqual(screen.text("input"), "word")
        screen.key("enter", modifiers: 0)
        XCTAssertNil(screen.openMenu)
        openMenu()
        type("c", at: 10)
        XCTAssertEqual(screen.openMenu?.selected, .cut)
        type("o", at: 10.0625)
        XCTAssertEqual(screen.openMenu?.selected, .copy)
        screen.key("escape", modifiers: 0)
        type("!", at: 11)
        XCTAssertEqual(screen.text("input"), "!")
    }

    func testAnEditMenuInAnEmbeddedScreenTakesItsOwnPresses() throws {
        let window = try make("VStack { Rect().frame(width: 200, height: 20); Media(\"screen:child\").fillWidth().fillHeight() }")
        let child = try make("state text = \"word\"\nVStack { TextField(\"Name\", binding: $text).frame(width: 180, height: 30) }")
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(CGSize(width: 200, height: 400), scale: 1, time: 0)
        let field = CGPoint(x: 100, y: 210)
        window.click(field, button: 1)
        let menu = try XCTUnwrap(child.openMenu), row = try XCTUnwrap(menu.rows.first { $0.command == .selectAll }).frame
        XCTAssertNil(window.openMenu)
        let all = CGPoint(x: row.midX, y: row.midY)
        window.click(all)
        XCTAssertNil(child.openMenu)
        window.frame(CGSize(width: 200, height: 400), scale: 1, time: 0.1)
        XCTAssertEqual(child.typing?.edit.selection.count, 4)
        window.click(field, button: 1)
        XCTAssertNotNil(child.openMenu)
        window.down(CGPoint(x: 5, y: 5), button: 0, clicks: 1, modifiers: 0)
        XCTAssertNil(child.openMenu)
    }

    func testAnImageTakesItsNaturalSizeOnceDecoded() throws {
        let folder = try temporaryFolder()
        let page = folder.appendingPathComponent("page.loom"), media = folder.appendingPathComponent("media.json")
        try """
        state box = ["width": 0]
        VStack {
          Image("photo:sample").geometry($box)
          if box.width > 40 { Text("wide").onAppear { emit("wide", box.width) } }
        }
        """.write(to: page, atomically: true, encoding: .utf8)
        try "{\"photo:sample\": \"sample.png\"}".write(to: media, atomically: true, encoding: .utf8)
        let screen = try Screen(Options([page.path, "--media", media.path]))
        var state: UInt32 = 0, widths: [String] = []
        screen.images.probe = { _ in (state, CGSize(width: 80, height: 60)) }
        screen.emitted = { widths += $1.map(\.text); return true }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(widths, [])
        state = 1
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(widths, ["80"])
    }

    func testAnEmbeddedScreenPassesTheWheelOnAtTheEndOfItsScroll() throws {
        let window = try make("""
        ScrollView { VStack {
            Media("screen:child").frame(width: 200, height: 60)
            Rect().frame(width: 200, height: 300).onTap { emit("below") }
        } }
        """), child = try make("""
        ScrollView { Rect().frame(width: 200, height: 200).onTap { emit("card") } }
        """)
        var events: [String] = []
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.hear { name, _ in events.append(name) }
        child.hear { name, _ in events.append(name) }
        window.frame(size, scale: 1, time: 0)
        let point = CGPoint(x: 50, y: 30)
        for _ in 0..<3 {
            window.scroll(point, dx: 0, dy: -100, precise: false)
            window.click(point)
        }
        XCTAssertEqual(events, ["card", "card", "below"])
    }

    func testASecretFieldGivesItsTextOnlyToTheHost() throws {
        let screen = try make("""
        VStack { TextField("Password").secretField("password").frame(width: 200, height: 100).onChange { emit("changed", newValue.length) } }
        """)
        var submitted = "", events: [String] = []
        screen.submitted = { submitted = $0 + ":" + $1 }
        screen.emitted = { events.append(([$0] + $1.map(\.text)).joined(separator: " ")); return true }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "password"))
        screen.setText("password", "secret")
        screen.key("enter", modifiers: 0)
        XCTAssertEqual(submitted, "password:secret")
        XCTAssertFalse(events.joined().contains("secret"))
    }

    func testARightToLeftViewReportsLogicalScrollValues() throws {
        for (modifier, expected) in [("", "-5 3 150 50"), (".flipsForRightToLeft()", "-5 3 150 50"), (".layoutDirection(.leftToRight)", "5 3 50 50")] {
            let screen = try make("Rect().frame(width: 200, height: 100)\(modifier).onScroll { emit(\"scroll\", dx, dy, x, y) }", rightToLeft: true)
            var events: [String] = []
            screen.emitted = { events.append($1.map(\.text).joined(separator: " ")); return true }
            screen.frame(size, scale: 1, time: 0)
            screen.scroll(point, dx: 5, dy: 3, precise: true)
            XCTAssertEqual(events, [expected], modifier)
        }
    }

    func testScrollIndicatorStaysInsideItsTrackAndCanBeHidden() throws {
        let screen = try open("""
        state showKnob = true
        ScrollView {
            Rect().frame(height: 400).fillWidth()
        }.fillWidth().fillHeight().elastic("none").scrollerInsets(top: 20, bottom: 10).scrollIndicators(showKnob)
        """)
        let scroll = try XCTUnwrap(screen.hit(point, { $0.kind == .scroll })?.element)
        let top = try XCTUnwrap(screen.knob(of: scroll))
        XCTAssertEqual(top.minY, 20)
        XCTAssertEqual(top.height, 24)
        screen.scroll(point, dx: 0, dy: -400, precise: true)
        XCTAssertEqual(screen.knob(of: scroll)?.maxY, 90)
        screen.show(["showKnob": .bool(false)])
        screen.frame(size, scale: 1, time: 1)
        let hidden = try XCTUnwrap(screen.hit(point, { $0.kind == .scroll })?.element)
        screen.move(CGPoint(x: hidden.frame.maxX - 3, y: 30), held: false)
        XCTAssertNil(screen.bar.shown)
        screen.scroll(point, dx: 0, dy: 400, precise: true)
        XCTAssertEqual(hidden.scrollOffset.y, 0)
    }

    func testAnEmbeddedScreenTakesDroppedFiles() throws {
        let window = try make("""
        VStack { Media("screen:child").fillWidth().fillHeight() }.onDrop { emit("window") }
        """), child = try make("""
        Rect().fillWidth().fillHeight().onDropHover { emit("hover", hovering) }.onDrop { emit("drop", files.count) }
        """), hoverOnly = try make("""
        Rect().fillWidth().fillHeight().onDropHover { emit("hover", hovering) }
        """)
        var events: [String] = []
        let record = { (name: String, arguments: [Value]) -> Bool in
            events.append(([name] + arguments.map(\.text)).joined(separator: " "))
            return true
        }
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.emitted = record
        child.emitted = record
        hoverOnly.emitted = record
        window.frame(size, scale: 1, time: 0)
        window.files = ["a", "b"]
        window.dropFiles(at: point)
        XCTAssertEqual(events, ["hover true", "drop 2", "hover false"])
        events = []
        window.embedded = { $0 == "screen:child" ? hoverOnly : nil }
        window.frame(size, scale: 1, time: 0)
        window.files = ["a"]
        window.dropFiles(at: point)
        XCTAssertEqual(events, ["hover true", "hover false", "window"])
    }

    func testATextMakesRoomForEachPictureOnceDecoded() throws {
        let folder = try temporaryFolder()
        let page = folder.appendingPathComponent("page.loom"), media = folder.appendingPathComponent("media.json")
        try """
        state box = nil
        HStack {
          Text { Span("#").image("photo:first"); Span("#").image("photo:second") }
            .font(size: 16).geometry($box).onChange { emit("width", newValue.width) }
          Spacer()
        }
        """.write(to: page, atomically: true, encoding: .utf8)
        try "{\"photo:first\": \"first.png\", \"photo:second\": \"second.png\"}".write(to: media, atomically: true, encoding: .utf8)
        let options = try Options([page.path, "--media", media.path, "--wait", "0", "--wait", "0", "--shot", folder.appendingPathComponent("shot.png").path])
        let screen = try Screen(options), pictures = ["photo:first", "photo:second"].compactMap(screen.images.picture)
        var decoded = 0, widths: [String] = []
        screen.images.probe = { (pictures.prefix(decoded).contains($0) ? 1 : 0, CGSize(width: 80, height: 60)) }
        screen.emitted = { widths += $1.map(\.text); return true }
        Desktop.pause = { _ in decoded += 1 }
        defer { Desktop.pause = nil }
        XCTAssertTrue(try Desktop.run(screen, options))
        let values = widths.compactMap(Double.init)
        guard values.count == 3 else { return XCTFail("\(widths)") }
        XCTAssertGreaterThan(values[0], 0)
        XCTAssertLessThan(values[0], 80)
        XCTAssertEqual(values[1], 80 + values[0] / 2, accuracy: 1)
        XCTAssertEqual(values[2], 160)
    }

    private func pictures(_ screen: Screen, _ names: [String]) throws -> [String: CGRect] {
        screen.images.wear(icons: nil, pictures: { ([UInt8(names.firstIndex(of: $0) ?? 0), 0, 0, 255], 1, 1) })
        let drawn = try paintedImages(names) { XCTAssertTrue(try Desktop.run(screen, Options(["pictures.loom", "--shot", temporaryFile(".png").path]))) }
        return Dictionary(drawn.map { ($0.name, $0.rect) }, uniquingKeysWith: { _, next in next })
    }

    func testAPictureInTextFollowsTheAlignmentOfItsLine() throws {
        let screen = try make("""
        VStack {
            for side in ["start", "center", "end"] {
                Text(spans: [["text": "A longer first line\\n"], ["image": side, "text": "*"]]).textAlign(side).fillWidth()
            }
        }
        """)
        let pictures = try pictures(screen, ["start", "center", "end"])
        XCTAssertEqual(try XCTUnwrap(pictures["start"]).minX, 1.25, accuracy: 0.25)
        XCTAssertEqual(try XCTUnwrap(pictures["center"]).midX, size.width / 2 + 1, accuracy: 1)
        XCTAssertEqual(try XCTUnwrap(pictures["end"]).maxX, size.width + 0.5, accuracy: 1)
    }

    func testFirstLineIndentFollowsTheAvailableWidth() throws {
        let screen = try make("""
        state width = 24
        state bounds = nil
        HStack {
            VStack {
                Text(" ").firstLineIndent(60).geometry($bounds).onChange { emit("width", newValue.width) }
            }.frame(width: width)
            Spacer()
        }
        """)
        let widths = geometryWidths(screen) {
            screen.frame(size, scale: 1, time: 0)
            screen.show(["width": .int(23)])
            screen.frame(size, scale: 1, time: 1)
            screen.show(["width": .int(140)])
            screen.frame(size, scale: 1, time: 2)
        }
        XCTAssertEqual(widths, [23, 22, 60])
    }

    func testAnUnboundedIndentIsRecheckedAtTheWidthLimit() throws {
        let label = "Text(\" \").firstLineIndent(60)"
        let screen = try make(label)
        let engine = LoomHostLayout(measurer: screen.type)
        for source in [label, "ZStack { \(label) }"] {
            let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), trust: .untrusted))
            let natural = engine.measurePage(runtime, CGSize(width: CGFloat.infinity, height: 100))
            let constrained = engine.measurePage(runtime, CGSize(width: natural.width, height: 100))
            XCTAssertEqual(natural.width, 60, source)
            XCTAssertEqual(constrained.width, 59, source)
        }
    }

    func testAFirstLineIndentMovesOnlyTheFirstLine() throws {
        let screen = try make("""
        VStack {
            for side in ["start", "center", "end"] {
                Text(spans: [["image": side + "1", "text": "*"], ["text": "\\n"], ["image": side + "2", "text": "*"]])
                    .firstLineIndent(40).textAlign(side).fillWidth()
            }
            HStack { Text(spans: [["image": "fit", "text": "*"]]).firstLineIndent(40); Text(spans: [["image": "next", "text": "*"]]); Spacer() }.spacing(0)
        }
        """, size: CGSize(width: size.width, height: 200))
        let pictures = try pictures(screen, ["start1", "start2", "center1", "center2", "end1", "end2", "fit", "next"])
        XCTAssertEqual(try XCTUnwrap(pictures["start1"]).minX, 41.25, accuracy: 0.25)
        XCTAssertEqual(try XCTUnwrap(pictures["start2"]).minX, 1.25, accuracy: 0.25)
        XCTAssertEqual(try XCTUnwrap(pictures["center1"]).midX, 21 + size.width / 2, accuracy: 1)
        XCTAssertEqual(try XCTUnwrap(pictures["center2"]).midX, size.width / 2 + 1, accuracy: 1)
        XCTAssertEqual(try XCTUnwrap(pictures["end1"]).maxX, size.width + 0.5, accuracy: 1)
        XCTAssertEqual(try XCTUnwrap(pictures["fit"]).minX, 41.25, accuracy: 0.25)
        XCTAssertEqual(try XCTUnwrap(pictures["next"]).minX, try XCTUnwrap(pictures["fit"]).maxX, accuracy: 1)
    }

    func testADragThatLeavesTheWindowAndReturnsDropsCleanly() throws {
        let screen = try open("Rect().fillWidth().fillHeight().onDropHover { emit(\"over\", hovering) }.onDrop { emit(\"drop\", files) }")
        XCTAssertTrue(screen.drawsRustPage)
        screen.files = ["/tmp/a"]
        XCTAssertEqual(seen { screen.dragFiles(to: point) }, ["over true"])
        XCTAssertEqual(seen { screen.dragFiles(to: nil) }, ["over false"])
        XCTAssertEqual(screen.files, [])
        screen.files = ["/tmp/b"]
        XCTAssertEqual(seen { screen.dragFiles(to: point) }, ["over true"])
        XCTAssertEqual(seen { XCTAssertTrue(screen.dropFiles(at: point)) }, ["drop [/tmp/b]", "over false"])
        XCTAssertEqual(screen.files, [])
    }

    func testAFileDroppedOntoAScrolledListHitsTheScrolledRow() throws {
        let screen = try open("ScrollView { VStack(spacing: 0) { for i in [0, 1, 2, 3] key i { Rect().frame(width: 200, height: 100).onDropHover { emit(\"over\", i, hovering) }.onDrop { emit(\"drop\", i, files) } } } }.frame(width: 200, height: 100)")
        XCTAssertTrue(screen.drawsRustPage)
        _ = screen.scroll(CGPoint(x: 100, y: 50), dx: 0, dy: -100, precise: true)
        screen.frame(size, scale: 1, time: 1)
        screen.files = ["/tmp/c"]
        XCTAssertEqual(seen { screen.dragFiles(to: CGPoint(x: 100, y: 50)) }, ["over 1 true"])
        XCTAssertEqual(seen { XCTAssertTrue(screen.dropFiles(at: CGPoint(x: 100, y: 50))) }, ["drop 1 [/tmp/c]", "over 1 false"])
        XCTAssertEqual(screen.files, [])
    }
}

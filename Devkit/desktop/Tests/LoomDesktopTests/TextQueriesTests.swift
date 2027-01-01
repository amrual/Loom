@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomUI
import XCTest

final class TextQueriesTests: ScreenTestCase {
    override func setUpWithError() throws {
        try super.setUpWithError()
        prepareDesktopText()
        _ = try Images(icons: nil, media: nil)
    }

    private func titleDocument() throws -> Document {
        try LoomCompiler.compile("""
        import text
        state size = []
        state answers = []
        state stored = ""
        state found = []
        on measure(font) { size = text.size("Title", font) }
        on layout(words, font) {
            answers = [text.measure(words, font, 90), text.size(words, font, 90), text.drawingSize(words, font), text.containerSize(words, font, 90),
                text.clusters(words, font, 90), text.frames(words, font, 90), text.lines(words, font, 90)]
        }
        on ask(prefix, suffix) { size = text.clusters("Title", ["style": prefix + suffix])[0].size }
        on save(name) { stored = name }
        on read() { size = text.clusters("Title", ["style": stored])[0].size }
        on inspect(font) { found = [text.clusters("Title", font)[0].size, text.size("Title", font)] }
        Rect()
        """)
    }

    private func fontPage(_ environment: LoomEnvironment? = nil) throws -> LoomRustSession {
        try XCTUnwrap(LoomHeadlessPage.open(document: titleDocument(), environment: environment, libraries: .standard, trust: .app))
    }

    func testADocumentWithoutAScreenMeasuresItsTextToo() throws {
        let source = """
        import text
        state size = [0, 0, 0]
        on measure(words, width) { size = text.measure(words, 13, width) }
        Rect()
        """
        let document = try LoomCompiler.compile(source), hosted = try Screen(document: document, title: "", size: CGSize(width: 10, height: 10), state: [:]), alone = LoomRules(document: document, libraries: .standard, trust: .app)
        for arguments: [Value] in [["One line", 400], ["Several words that need more than one line", 90]] {
            hosted.runtime.handle("measure", arguments)
            alone.handle("measure", arguments)
            XCTAssertEqual(alone.value(of: "size"), hosted.runtime.value(of: "size"))
            XCTAssertGreaterThan(alone.value(of: "size")?.asList?.last?.asInt ?? 0, 0)
        }
    }

    #if !canImport(CoreText)
    private final class Fonts: LoomEnvironment, LoomTextFontProvider {
        let loomTextStyles = ["label", "label.bold"]
        var points: CGFloat = 21
        func localized(_ key: String) -> String { key }
        func loomTextFont(style: String, weight: String?, size: CGFloat?) -> LoomFont? {
            guard style == "label" else { return nil }
            return LoomFont.systemFont(ofSize: size ?? (weight == "bold" ? 29 : points), weight: weight.map { LoomFontWeight(named: $0) } ?? .bold)
        }
    }

    func testATextWithoutAScreenHasTheFontThatItsEnvironmentGivesToAStyle() throws {
        let fonts = Fonts()
        let runtime = try fontPage()
        func answers(_ font: Value) -> [Value] {
            XCTAssertTrue(runtime.handle("layout", ["Several words that need more than one line", font]))
            return runtime.value(of: "answers")?.asList ?? []
        }
        let plain = answers(["style": "label"]), unknown = answers(["style": "other", "weight": "medium"])
        runtime.environment = fonts
        XCTAssertNotEqual(answers(["style": "label"]), plain)
        XCTAssertEqual(answers(["style": "other", "weight": "medium"]), unknown)
        for (styled, exact): (Value, Value) in [
            (["style": "label"], ["size": 21, "weight": "bold"]), (["style": "label", "weight": "medium"], ["size": 21, "weight": "medium"]),
            (["style": "label", "weight": "bold"], ["size": 29, "weight": "bold"]),
            (["style": "title"], ["size": 20, "weight": "semibold"]),
            (["style": "label", "size": 17], ["size": 17, "weight": "bold"]),
            (["style": "label", "truncation": "middle", "kern": 2], ["size": 21, "weight": "bold", "truncation": "middle", "kern": 2]),
        ] {
            XCTAssertEqual(answers(styled), answers(exact))
            XCTAssertEqual(answers(styled).count, 7)
            XCTAssertFalse(answers(styled).contains(.null))
        }
        fonts.points = 30
        XCTAssertEqual(answers(["style": "label"]), answers(["size": 30, "weight": "bold"]))
    }

    func testAPageComputesTheNameOfAStyle() throws {
        let page = try fontPage(Fonts())
        for (suffix, size) in [("bel", 21.0), ("ter", 13.0), ("bel", 21.0)] {
            XCTAssertTrue(page.handle("ask", ["la", .string(suffix)]))
            XCTAssertEqual(page.value(of: "size")?.asDouble, size)
        }
    }

    func testAStyleSavedInTheStateHasTheFontOfTheProviderThatThePageGotLast() throws {
        let first = Fonts(), second = Fonts()
        second.points = 40
        let page = try fontPage(first)
        XCTAssertTrue(page.handle("save", ["label"]))
        for (provider, size) in [(first, 21.0), (second, 40.0), (first, 21.0)] {
            page.environment = provider
            XCTAssertTrue(page.handle("read"))
            XCTAssertEqual(page.value(of: "size")?.asDouble, size)
        }
    }
    #endif

    func testAPageIsMeasuredInTheFamilyOfItsThemeBeforeAScreenIsShown() throws {
        let document = try LoomCompiler.compile("import text\nText(str(text.measure(\"mmmm\", 13)[0]))")
        func measured(_ family: LoomFontFamily?) throws -> (page: String, drawn: String) {
            var theme = LoomTheme(colors: [:], isDark: false)
            theme.fontFamily = family
            let screen = try Screen(document: document, title: "", size: CGSize(width: 300, height: 100), state: [:], palette: Palette(theme))
            let drawn = screen.type.oneLine("mmmm", screen.type.palette.face(FontSpec(size: 13))).size.width
            return (screen.runtime.root.style.text, Value.double(drawn).text)
        }
        let system = try measured(nil), serif = try measured(.serif)
        XCTAssertEqual(system.page, system.drawn)
        XCTAssertEqual(serif.page, serif.drawn)
        XCTAssertNotEqual(system.page, serif.page)
    }

    #if os(Linux) || os(Windows)
    func testTheAppLearnsWhichFamilyDrawsAFont() throws {
        let query = try XCTUnwrap(LoomStandardLibrary.environmentQueries["text.clusters"])
        func family(_ design: Value) -> Value? {
            guard case let .record(cluster)? = query(["A", ["size": 13, "design": design]], nil).asList?.first else { return nil }
            return cluster["font"]
        }
        XCTAssertEqual(["", "serif", "monospaced"].map(family), [Palette.system, Palette.serif, Palette.monospaced].map(Value.string))
    }
    #endif

    func testAPageMeasuresAgainWhenItsFontsChangeWhileItIsOpen() throws {
        let size = CGSize(width: 300, height: 100), screen = try open("""
        import text
        state width = 0
        on measure(font) { width = text.measure("Title", font)[0] }
        Text(str(text.measure("Title", ["style": "title"])[0]))
        """, size: size)
        func measured(_ font: Value) -> String? {
            screen.runtime.handle("measure", [font])
            return screen.runtime.value(of: "width")?.text
        }
        let rule = LoomRules(document: screen.runtime.document, environment: screen.runtime.environment, libraries: .standard, trust: .app)
        func ruled(_ font: Value) -> String? { rule.run("measure", [font], reading: "width")?.text }
        func wear(_ points: CGFloat) {
            var theme = screen.theme, fonts = theme.fonts
            fonts["title"] = (points, "bold")
            theme.adopt([:], fonts: fonts)
            screen.wear(theme)
        }
        let first = screen.runtime.root.style.text
        XCTAssertEqual(ruled(["style": "title"]), first)
        XCTAssertEqual(first, Value.double(screen.type.oneLine("Title", screen.type.palette.face(FontSpec(style: "title"))).size.width).text)
        wear(40)
        XCTAssertNotEqual(measured(["style": "title"]), first)
        XCTAssertEqual(measured(["style": "title"]), measured(["size": 40, "weight": "bold"]))
        XCTAssertEqual(ruled(["style": "title"]), ruled(["size": 40, "weight": "bold"]))
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(screen.runtime.root.style.text, measured(["size": 40, "weight": "bold"]))
        wear(60)
        screen.frame(size, scale: 1, time: 2)
        let drawn = screen.runtime.root.style.text
        XCTAssertEqual(drawn, measured(["size": 60, "weight": "bold"]))
        XCTAssertNotEqual(drawn, measured(["size": 40, "weight": "bold"]))
    }

    func testAnOpenPageHasTheFontsOfTheEnvironmentThatItGotLast() throws {
        let size = CGSize(width: 10, height: 10), rect = try LoomCompiler.compile("Rect()")
        let screens = try [20, 40].map { points in
            var theme = LoomTheme(colors: [:], isDark: false)
            theme.fontSizes = ["title": (points, "bold")]
            return try Screen(document: rect, title: "", size: size, state: [:], palette: Palette(theme))
        }
        let page = try fontPage()
        func answers(_ font: Value) -> [Value] {
            page.handle("inspect", [font])
            return page.value(of: "found")?.asList ?? []
        }
        for (screen, points) in [(0, 20), (1, 40), (0, 20), (1, 40)] {
            page.environment = screens[screen].runtime.environment
            let styled = answers(["style": "title"])
            XCTAssertEqual(styled.first?.asDouble, Double(points))
            XCTAssertEqual(styled, answers(["size": .int(points), "weight": "bold"]))
        }
    }

    func testAPageOfTheAppHasTheFontsThatItsThemeGivesToAStyle() throws {
        let document = try titleDocument()
        var theme = LoomTheme(colors: [:], isDark: false)
        theme.nativeFonts = ["own": .systemFont(ofSize: 24, weight: .bold), "address": .monospacedSystemFont(ofSize: 17, weight: .regular)]
        func size(_ font: Value) -> Value? {
            let environment = LoomUIContext(theme: theme, localize: { $0 }).makeEnvironment()
            return LoomRules(document: document, environment: environment, libraries: .standard, trust: .app).run("measure", [font], reading: "size")
        }
        let exact = size(["size": 24, "weight": "bold"])
        XCTAssertNotEqual(exact, size(["size": 13]))
        XCTAssertEqual(size(["style": "own"]), exact)
        XCTAssertEqual(size(["style": "address"]), size(["size": 17, "monospaced": true]))
        XCTAssertNotEqual(size(["style": "address"]), size(["size": 17]))
        XCTAssertEqual(size(["style": "body"]), size(["size": 13]))
        theme.fontFamily = .monospaced
        XCTAssertEqual(size(["style": "body"]), size(["size": 13, "monospaced": true]))
        theme = LoomTheme(colors: [:], fontSizes: [:], isDark: false)
        XCTAssertEqual(size(["style": "title"]), size(["size": 13]))
        theme = LoomTheme(colors: [:], isDark: false)
        XCTAssertEqual(size(["style": "title"]), size(["size": 20, "weight": "semibold"]))
    }

    private final class Planner: LoomEnvironment, LoomTextFontProvider {
        let theme: LoomTheme
        var loomTextStyles: [String] { Array(Set(theme.fontSizes.keys).union(theme.nativeFonts.keys)) }
        init(_ theme: LoomTheme) { self.theme = theme }
        func localized(_ key: String) -> String { key }
        func loomTextFont(style: String, weight: String?, size: CGFloat?) -> LoomFont? { theme.font(FontSpec(style: style, size: size, weight: weight)) }
    }

    private func measurements(_ document: Document, _ theme: LoomTheme) throws -> (Screen, ([String: Value]) -> [Value?]) {
        let environments: [LoomEnvironment] = [LoomUIContext(theme: theme, localize: { $0 }).makeEnvironment(), Planner(theme)]
        let rules = environments.map { LoomRules(document: document, environment: $0, libraries: .standard, trust: .app) }
        let screen = try Screen(document: document, title: "", size: CGSize(width: 10, height: 10), state: [:], palette: Palette(theme))
        func sizes(_ font: [String: Value]) -> [Value?] {
            screen.runtime.handle("measure", [.record(LoomRecord(font))])
            return rules.map { $0.run("measure", [.record(LoomRecord(font))], reading: "size") } + [screen.runtime.value(of: "size")]
        }
        return (screen, sizes)
    }

    func testAWeightOfAStyleHasTheFontThatTheThemeGivesToAll() throws {
        let document = try titleDocument()
        var theme = LoomTheme(colors: [:], isDark: false)
        theme.nativeFonts = [
            "probe": .systemFont(ofSize: 14), "probe.bold": .systemFont(ofSize: 28, weight: .bold), "probe.light": .monospacedSystemFont(ofSize: 11, weight: .light),
            "alone.bold": .systemFont(ofSize: 20, weight: .bold), "own": .systemFont(ofSize: 24, weight: .semibold), "body": .systemFont(ofSize: 16, weight: .medium),
        ]
        let (screen, sizes) = try measurements(document, theme)
        XCTAssertEqual(sizes(["style": "probe", "weight": "bold"]), sizes(["size": 28, "weight": "bold"]))
        XCTAssertNotEqual(sizes(["style": "probe", "weight": "bold"]), sizes(["size": 14, "weight": "bold"]))
        XCTAssertEqual(screen.type.palette.face(FontSpec(style: "probe", weight: "bold", monospaced: true)).size, 13)
        for look: [String: Value] in [["monospaced": true], ["name": "Menlo"]] {
            let asked = sizes(look.merging(["style": "probe", "weight": "bold"]) { $1 })
            let exact = [28, 13].map { sizes(["size": .int($0), "weight": "bold", "monospaced": true]) }
            XCTAssertEqual(asked, [exact[0][0], exact[0][1], exact[1][2]])
        }
        let looks: [[String: Value]] = [
            [:], ["monospaced": true], ["monospaced": false], ["digits": true], ["design": "default"], ["design": "serif"], ["design": "rounded"], ["design": "monospaced"], ["design": "app"],
            ["features": "tnum"], ["features": "none"], ["features": ["ss01"]],
        ]
        for style in ["probe", "alone", "own", "body", "title"] {
            for weight in [nil] + LoomFontWeight.names.map(Optional.some) {
                for size: CGFloat? in [nil, 14, 17, 28] {
                    for look in looks {
                        var spec = FontSpec(style: style, size: size, weight: weight, monospaced: look["monospaced"]?.isTruthy, digits: look["digits"]?.isTruthy)
                        spec.design = look["design"].map(FontSpec.designCode) ?? 0
                        spec.featureSet = look["features"].map(LoomFontFeatures.set) ?? 0
                        let font = theme.font(spec), face = screen.type.palette.face(spec)
                        XCTAssertEqual([face.size, face.weight], [Double(font.pointSize), font.weight.number], "\(style) \(look)")
                        var asked = look, exact = look
                        asked["style"] = .string(style)
                        asked["size"] = size.map { .double(Double($0)) }
                        asked["weight"] = weight.map(Value.string)
                        let named = theme.font(FontSpec(style: style, size: size, weight: weight))
                        let sized = [named, font].map { font in
                            exact["size"] = .double(Double(font.pointSize))
                            exact["weight"] = .string(font.weight.name)
                            exact["monospaced"] = font.isMonospaced ? .bool(true) : look["monospaced"]
                            return sizes(exact)
                        }
                        XCTAssertEqual(sizes(asked), [sized[0][0], sized[0][1], sized[1][2]], "\(asked)")
                    }
                }
            }
        }
    }

    func testANamedStyleIsMeasuredInItsOwnFamily() throws {
        let document = try titleDocument()
        var theme = LoomTheme(colors: [:], isDark: false)
        theme.nativeFonts = [
            "own": .systemFont(ofSize: 14), "story": .systemFont(ofSize: 14).designed("serif", size: 14),
            "story.bold": .monospacedSystemFont(ofSize: 17, weight: .bold), "story.light": .systemFont(ofSize: 14, weight: .light),
        ]
        #if os(Linux)
        theme.nativeFonts["file"] = LoomFont(face: LoomFontFace(name: "DejaVu Serif"), size: 14)
        #endif
        let (_, sizes) = try measurements(document, theme)
        let serif = sizes(["size": 14, "design": "serif"])
        XCTAssertNotEqual(serif, sizes(["size": 14]))
        XCTAssertEqual(sizes(["style": "story"]), serif)
        XCTAssertEqual(sizes(["style": "story", "weight": "medium"]), serif)
        XCTAssertEqual(sizes(["style": "story", "weight": "bold"]), sizes(["size": 17, "weight": "bold", "monospaced": true]))
        XCTAssertEqual(sizes(["style": "story", "weight": "light"]), sizes(["size": 14, "weight": "light"]))
        XCTAssertEqual(sizes(["style": "story", "size": 17]), sizes(["size": 17]))
        #if os(Linux)
        XCTAssertEqual(sizes(["style": "file"]), serif)
        let input = sizes(["style": "own", "weight": "bold", "monospaced": true]).map { $0?.asList?.first }
        XCTAssertEqual(input, [.double(42.1435546875), .double(42.1435546875), .double(39.13330078125)])
        #endif
    }

    func testAStyleKeepsItsWeightsInAFamilyWithOnlyTwo() throws {
        var theme = LoomTheme(colors: [:], isDark: false)
        theme.fontFamily = LoomFontFamily(id: "two", font: { size, weight, _ in .systemFont(ofSize: size, weight: weight >= .semibold ? .bold : .regular) })
        let document = try titleDocument()
        let rule = LoomRules(document: document, environment: LoomUIContext(theme: theme, localize: { $0 }).makeEnvironment(), libraries: .standard, trust: .app)
        func size(_ font: Value) -> Value? { rule.run("measure", [font], reading: "size") }
        for (style, points) in [("body", 13), ("title", 20)] {
            for weight in ["regular", "bold"] {
                XCTAssertEqual(size(["style": .string(style), "weight": .string(weight)]), size(["size": .int(points), "weight": .string(weight)]), "\(style) \(weight)")
            }
            XCTAssertNotEqual(size(["style": .string(style), "weight": "regular"]), size(["style": .string(style), "weight": "bold"]))
        }
    }

    func testAFontNotificationWithoutANewLetterAsksForNoFlush() throws {
        let size = CGSize(width: 300, height: 100), screen = try open("import text\nRect().frame(width: text.measure(\"Hello, жизнь\", 13)[0], height: 12)", size: size)
        var flushes = 0
        screen.needsFlush = { flushes += 1 }
        _ = screen.session.layout(in: size)
        XCTAssertEqual(flushes, 0)
        for _ in 0..<2 {
            let shaper = LoomTextShapers.current
            LoomTextShapers.current = shaper
            _ = screen.session.layout(in: size)
            XCTAssertEqual(flushes, 0)
        }
    }

    func testAPageWithoutAThemeOfItsOwnHasTheDefaultFonts() throws {
        let document = try titleDocument()
        for environment: LoomEnvironment? in [nil, Environment()] {
            let page = LoomRules(document: document, environment: environment, libraries: .standard, trust: .app)
            func size(_ font: Value) -> Value? { page.run("measure", [font], reading: "size") }
            for (style, (points, weight)) in LoomThemeFonts.styles {
                XCTAssertGreaterThan(size(["style": .string(style)])?.asList?.first?.asDouble ?? 0, 0, style)
                XCTAssertEqual(size(["style": .string(style)]), size(["size": .double(Double(points)), "weight": .string(weight)]), style)
            }
        }
    }
}

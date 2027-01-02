@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore; import LoomUI
@testable import LoomNavigation
import XCTest
#if os(Windows)
import ucrt
#endif

final class FlightTests: XCTestCase {
    private static let size = CGSize(width: 400, height: 400)
    private var reduceMotion: Bool?

    override func setUp() {
        reduceMotion = LoomStandardLibrary.reduceMotionOverride
        LoomStandardLibrary.reduceMotionOverride = false
    }

    override func tearDown() {
        LoomStandardLibrary.reduceMotionOverride = reduceMotion
        closeWindow()
        HeldClock.letGo()
    }

    private func retainPageBetweenFrames() {
        let key = "LOOM_CAPTURE_RETAIN_RESOURCES"
        guard ProcessInfo.processInfo.environment[key] == nil else { return }
        #if os(Windows)
        _ = _putenv_s(key, "1")
        addTeardownBlock { _ = _putenv_s(key, "") }
        #else
        setenv(key, "1", 1)
        addTeardownBlock { _ = unsetenv(key) }
        #endif
    }

    private func closeWindow() { Desktop.endDocuments() }

    private final class Scene {
        let window: Screen
        let documents: [String: Screen]
        var size = FlightTests.size
        var scale = 1.0

        init(_ layout: String, _ documents: [String: String], rightToLeft: Bool = false) throws {
            window = try FlightTests.document(layout, rightToLeft: rightToLeft)
            self.documents = try documents.mapValues { try FlightTests.document($0, rightToLeft: rightToLeft) }
            for host in [window] + self.documents.values { host.embedded = { [pages = self.documents] in pages[$0] } }
            Desktop.screen = nil
            Desktop.screen = window
        }

        subscript(_ name: String) -> Screen { documents[name]! }

        func frame(_ time: Double) {
            if capture != nil || window.drawsRustPage { return window.frame(size, scale: scale, time: time) }
            XCTAssertNoThrow(try captureData(size, scale, frame: { self.window.frame(self.size, scale: $0, time: time) }))
        }

        func showAsDrawn() throws { try LoomDesktopTests.showAsDrawn([window] + documents.values) }

        var due: Double? { window.flights?.next }
        var painterWake: Double? { ([window] + Array(documents.values)).compactMap { $0.hostedPage?.nextWake ?? $0.painter.wake }.min() }
        var isAtRest: Bool { due == nil && painterWake == nil && window.flights?.isIdle != false }
    }

    private static func document(_ source: String, rightToLeft: Bool = false) throws -> Screen {
        let made = try Screen(document: try LoomCompiler.compile(source), title: "", size: size, state: [:], rightToLeft: rightToLeft)
        made.clock.uptime = { 0 }
        return made
    }

    private static let layout = """
    state composer = true
    state top = 100
    ZStack(alignment: .topLeading) {
        Media("list").frame(width: 400, height: 300).margin(top: top)
        if composer { Media("input").frame(width: 400, height: 60) }
    }.frame(width: 400, height: 400, alignment: .topLeading)
    """

    private static let composer = """
    ZStack(alignment: .topLeading) {
        Rect().fill("#ff0000").cornerRadius(12).frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send").id("field")
    }.frame(width: 400, height: 60, alignment: .topLeading)
    """

    private static let history = """
    state rows = [1]
    state got = []
    ZStack(alignment: .topLeading) {
        VStack(alignment: .leading, spacing: 10) {
            for k in rows key k {
                Rect().fill("#0000ff").frame(width: 120 + k * 10, height: 30).margin(leading: 200)
                    .flightTarget("send", hold: 0.2)
                    .onFlight { got = got + [mergeRecord(landing, ["k": k])] }
                    .id("row\\(k)")
            }
        }
    }.frame(width: 400, height: 300, alignment: .topLeading)
    """

    private func open(_ list: String = history, input: String = composer, layout: String = layout, retainingPage: Bool = false) throws -> Scene {
        if retainingPage { retainPageBetweenFrames() }
        let scene = try Scene(layout, ["list": list, "input": input])
        scene.frame(0)
        return scene
    }

    private func rows(_ values: ClosedRange<Int>) -> Value { .list(values.map { .int($0) }) }

    private func showRows(_ count: Int, in scene: Scene, at time: Double) {
        scene["list"].runtime.set("rows", rows(1...count))
        scene.frame(time)
    }

    private func launch(_ scene: Scene, _ count: Int = 2) {
        XCTAssertTrue(scene["input"].launchFlight("send"))
        showRows(count, in: scene, at: 0.1)
    }

    private func landings(_ screen: Screen) -> [LoomRecord] { records(screen.runtime.value(of: "got")) }
    private func records(_ got: Value?) -> [LoomRecord] { got?.asList?.compactMap { if case let .record(record) = $0 { return record }; return nil } ?? [] }

    private func numbers(_ record: LoomRecord?, _ names: String...) -> [Double?] { names.map { record?[$0]?.asDouble } }

    private func box(_ value: Value?) -> [Double?] {
        guard case let .record(record)? = value else { return [] }
        return numbers(record, "x", "y", "w", "h")
    }

    private func element(_ id: String, in screen: Screen) throws -> Element { try XCTUnwrap(find(screen, id), id) }

    private func shot(scale: Double = 1, advance: @escaping (Int) -> Bool = { _ in false }, _ body: @escaping () -> Void) throws -> Data {
        try captureData(Self.size, scale, frame: { _ in body() }, step: advance)
    }

    private func shot(_ source: String) throws -> Data {
        let screen = try Self.document(source)
        return try shot { screen.frame(Self.size, scale: 1, time: 0) }
    }

    private func shot(of views: String...) throws -> Data { try shot("ZStack(alignment: .topLeading) {\n\(views.joined(separator: "\n"))\n}.frame(width: 400, height: 400, alignment: .topLeading)") }

    private static let source = "Rect().fill(\"#ff0000\").cornerRadius(12).frame(width: 200, height: 40).margin(leading: 20, top: 10)"
    private static let squareComposer = composer.replacingOccurrences(of: ".cornerRadius(12)", with: "")

    private static func box(_ color: String, _ x: Int, _ y: Int, _ width: Int, _ height: Int) -> String {
        "Rect().fill(\"\(color)\").frame(width: \(width), height: \(height)).margin(leading: \(x), top: \(y))"
    }

    private static let target = "Rect().fill(\"#0000ff\").frame(width: 50, height: 40).flightTarget(\"send\", hold: 0.5)"

    private static func list(_ view: String) -> String {
        "state rows = [1]\nZStack(alignment: .topLeading) { if count(rows) > 1 { \(view) } }.frame(width: 400, height: 300, alignment: .topLeading)"
    }

    func testAFlightWithoutATargetEndsAfterItsTimeoutAndLeavesNothing() throws {
        let scene = try open()
        weak var picture: FlightPicture?
        XCTAssertTrue(scene["input"].launchFlight("send", parks: true, timeout: 0.1))
        scene.frame(0.05)
        picture = try XCTUnwrap(scene.window.flights).held.values.first
        XCTAssertNotNil(picture)
        XCTAssertEqual(scene.due, 0.1)
        XCTAssertNil(scene.painterWake, "a waiting flight asks for no frames")
        _ = try shot { scene.frame(0.11) }
        XCTAssertFalse(scene["input"].isFlightPending("send"))
        XCTAssertEqual(loom_host_page_pace(), 1.0 / 60, accuracy: 1e-8, "the parked snapshot fades")
        scene.frame(0.2)
        XCTAssertNotNil(picture)
        scene.frame(0.27)
        XCTAssertNil(picture)
        XCTAssertTrue(scene.isAtRest)
    }

    func testAParkedSnapshotWaitsAtTheSourceAndGoesWhenATargetTakesOver() throws {
        let red = Self.box("#ff0000", 20, 10, 200, 40), first = Self.box("#0000ff", 200, 100, 130, 30), second = Self.box("#0000ff", 200, 140, 140, 30)
        for (parks, waiting) in [(true, [first, red]), (false, [first])] {
            let scene = try open(input: Self.squareComposer, retainingPage: true)
            XCTAssertTrue(scene["input"].launchFlight("send", parks: parks))
            scene.window.runtime.set("composer", .bool(false))
            XCTAssertEqual(try shot { scene.frame(0.1) }, try shot(of: waiting.joined(separator: "\n")))
            scene["list"].runtime.set("rows", rows(1...2))
            XCTAssertEqual(try shot { scene.frame(0.2) }, try shot(of: first, second))
        }
    }

    func testTheSnapshotIsThePictureOfTheSourceAtTheLaunch() throws {
        let scene = try open("""
        state name = ""
        ZStack(alignment: .topLeading) { Image(name).contentMode("stretch").frame(width: 100, height: 20).margin(leading: 7, top: 9) }.frame(width: 400, height: 300, alignment: .topLeading)
        """, input: Self.composer.replacingOccurrences(of: "\"#ff0000\"", with: "color").replacingOccurrences(of: ".cornerRadius(12)", with: "").replacingOccurrences(of: "ZStack", with: "state color = \"#ff0000\"\nZStack"), retainingPage: true)
        XCTAssertTrue(scene["input"].launchFlight("send"))
        scene["input"].runtime.set("color", .string("#00ff00"))
        scene.window.runtime.set("composer", .bool(false))
        scene["list"].runtime.set("name", .string(LoomFlightRecord.ghostPrefix + "1"))
        let red = "Rect().fill(\"#ff0000\").frame(width: 100, height: 20).margin(leading: 7, top: 109)"
        XCTAssertEqual(try shot { scene.frame(0.1) }, try shot("ZStack(alignment: .topLeading) { \(red) }.frame(width: 400, height: 400, alignment: .topLeading)"))
        scene.frame(1.1)
        XCTAssertEqual(try shot { scene.frame(1.2) }, try shot("ZStack { }.frame(width: 400, height: 400)"), "a ghost of a flight that is over draws nothing")
    }

    func testGlassBackdropsAndBlendsAreDrawnFlatIntoTheSnapshot() throws {
        let red: [UInt8] = [0, 0, 255, 255]
        let looks: [(String, [UInt8])] = [(".backdrop(\"menu\")", red), (".backdrop(blur: 10)", red), (".blend(\"multiply\")", red), (".rotation(20)", red), (".blur(4)", red), (".opacity(0.5)", [0, 0, 128, 128])]
        for (look, middle) in looks {
            let scene = try open(input: Self.composer.replacingOccurrences(of: ".cornerRadius(12)", with: ".cornerRadius(12)" + look), retainingPage: true)
            XCTAssertTrue(scene["input"].launchFlight("send"), look)
            let held = try XCTUnwrap(scene.window.flights).held
            XCTAssertEqual(held.count, 1, look)
            XCTAssertEqual(try picturePixel(held.values.first, 100, 20), middle, look)
        }
    }

    func testTheSnapshotHasThePixelsOfTheScreen() throws {
        let scene = try open(), list = scene["list"]
        scene.scale = 2
        var size: [UInt32] = []
        _ = try shot(scale: 2) {
            scene.frame(0)
            scene["input"].launchFlight("send")
            size = scene.window.flights?.held.values.first.map { [loom_image_width($0.id), loom_image_height($0.id)] } ?? []
        }
        XCTAssertEqual(size, [400, 80])
        showRows(2, in: scene, at: 0.1)
        XCTAssertEqual(numbers(landings(list).first, "x", "y", "w", "h"), [-180, -130, 200, 40])
    }

    func testTheSnapshotContainsTheDocumentInsideTheSourceAndLeavesItAlone() throws {
        retainPageBetweenFrames()
        let scene = try Scene(Self.layout, [
            "list": Self.history,
            "input": """
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    Rect().fill("#ff0000").frame(width: 200, height: 40)
                    Media("inner").frame(width: 100, height: 40).margin(leading: 50)
                }.frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send")
            }.frame(width: 400, height: 60, alignment: .topLeading)
            """,
            "inner": "Rect().fill(\"#00ff00\").frame(width: 100, height: 40)",
        ])
        scene.frame(0)
        let inner = scene["inner"], place = inner.placement.apply(.zero)
        XCTAssertTrue(scene["input"].launchFlight("send"))
        let picture = scene.window.flights?.held.values.first
        XCTAssertEqual([try picturePixel(picture, 25, 20), try picturePixel(picture, 100, 20)], [[0, 0, 255, 255], [0, 255, 0, 255]])
        XCTAssertEqual(inner.placement.apply(.zero), place)
    }

    func testAProtectedViewGivesNoPicture() throws {
        let inside = """
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { SECRET }.frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send")
        }.frame(width: 400, height: 60, alignment: .topLeading)
        """, secret = "Rect().frame(width: 30, height: 30).preventsCapture()"
        let protected: [(String, String, String)] = [
            ("the source", Self.layout, Self.composer.replacingOccurrences(of: ".flightSource", with: ".preventsCapture().flightSource")),
            ("a view around it", Self.layout, Self.composer + ".preventsCapture()"),
            ("a view inside it", Self.layout, inside.replacingOccurrences(of: "SECRET", with: secret)),
            ("the host of its document", Self.layout.replacingOccurrences(of: "Media(\"input\")", with: "Media(\"input\").preventsCapture()"), Self.composer),
            ("a document inside it", Self.layout, inside.replacingOccurrences(of: "SECRET", with: "Media(\"inner\").frame(width: 100, height: 40)")),
        ]
        for (name, layout, input) in protected {
            let scene = try Scene(layout, ["list": Self.history, "input": input, "inner": "ZStack { \(secret) }"])
            scene.frame(0)
            let isRefused = !["the host of its document", "a document inside it"].contains(name)
            XCTAssertEqual(scene["input"].launchFlight("send", parks: true), !isRefused, name)
            XCTAssertEqual(scene.window.flights?.held.count ?? 0, 0, name)
            showRows(2, in: scene, at: 0.1)
            let landing = landings(scene["list"]).first
            XCTAssertEqual(numbers(landing, "x", "y", "w", "h"), isRefused ? numbers(nil, "x", "y", "w", "h") : [-180, -130, 200, 40], name)
            XCTAssertEqual(landing?["ghost"], isRefused ? nil : .null, name)
            scene.frame(0.31)
            XCTAssertTrue(scene.isAtRest, name)
        }
    }

    func testAProtectedTargetIsNotLiftedAndKeepsTheShieldUp() throws {
        let scene = try open(Self.list("ZStack { \(Self.target) }.frame(width: 50, height: 40).preventsCapture().keyframes(opacity: [0, 1], duration: 0.3, since: 0.1)"))
        launch(scene)
        XCTAssertFalse(scene["list"].isFlightLanding("send"))
        XCTAssertEqual(scene["list"].hostedPage?.airborne, [])
        XCTAssertTrue(scene.window.showsGuarded)
    }

    func testATargetThatIsProtectedInTheAirShieldsItsWindow() throws {
        for isLed in [false, true] {
            let scene = try open("state locked = false\n" + Self.list("ZStack { \(Self.target) }.frame(width: 50, height: 40).preventsCapture(locked)")), list = scene["list"]
            launch(scene)
            scene.frame(0.11)
            XCTAssertTrue(list.isFlightLanding("send"))
            XCTAssertTrue(scene.window.showsGuarded, "a changed page is unknown until it is drawn")
            try scene.showAsDrawn()
            XCTAssertFalse(scene.window.showsGuarded)
            if isLed {
                XCTAssertNotNil(scene.window.leadPage())
                _ = windowAnswer(scene.window, scene.size, 0.11)
                try scene.showAsDrawn()
                XCTAssertEqual(windowAnswer(scene.window, scene.size, 0.11).map { $0 & 2 }, 0)
            }
            list.runtime.set("locked", .bool(true))
            if isLed {
                XCTAssertEqual(windowAnswer(scene.window, scene.size, 0.12).map { $0 & 2 }, 2)
            } else {
                scene.frame(0.12)
            }
            (list.pageGuarded, scene.window.pageGuarded) = (false, false)
            XCTAssertEqual(list.hostedPage?.airborne.isEmpty, false)
            XCTAssertTrue(list.movesGuarded, "the view in the air is protected by itself")
        }
    }

    private final class Window: TestRenderWindow {
        var reasons: [UInt32] = []
        override func redraw(_ reason: UInt32) { reasons.append(reason) }

        func take(_ scene: Scene) {
            Desktop.screen = nil
            screen = scene.window
        }

        func answer(_ scene: Scene, at time: Double) -> (isShielded: Bool?, asksAgain: Bool) {
            reasons = []
            let flags = windowAnswer(scene.window, scene.size, time)
            return (flags.map { $0 & 2 == 2 }, reasons.contains(61))
        }
    }

    func testALedWindowLandsItsFlightsAndRestsAfterwards() throws {
        let scene = try open(), window = Window(), list = scene["list"]
        window.take(scene)
        window.perform {
            XCTAssertNotNil(scene.window.leadPage())
            XCTAssertFalse(window.answer(scene, at: 0.05).asksAgain)
            XCTAssertTrue(scene["input"].launchFlight("send", parks: true))
            list.runtime.set("rows", rows(1...2))
            XCTAssertTrue(window.answer(scene, at: 0.1).asksAgain)
            XCTAssertTrue(list.isFlightLanding("send"))
            XCTAssertEqual(numbers(landings(list).first, "x", "y", "w", "h"), [-180, -130, 200, 40])
            for time in [0.2, 0.5, 1, 1.5] { _ = window.answer(scene, at: time) }
            XCTAssertFalse(list.isFlightLanding("send"))
            XCTAssertEqual(scene.window.flights?.isIdle, true)
            XCTAssertFalse(window.answer(scene, at: 1.6).asksAgain)
        }
    }

    func testAnUnprotectedFlightIsOpenOneFrameAfterItsPageChanged() throws {
        let scene = try open("state title = 1\n" + Self.list("Rect().frame(width: title, height: 1)\n\(Self.target)")), window = Window(), list = scene["list"]
        window.take(scene)
        try window.perform {
            XCTAssertNotNil(scene.window.leadPage())
            XCTAssertTrue(scene["input"].launchFlight("send"))
            list.runtime.set("rows", rows(1...2))
            _ = window.answer(scene, at: 0.1)
            XCTAssertTrue(list.isFlightLanding("send"))
            list.runtime.set("title", .int(2))
            let changed = window.answer(scene, at: 0.11)
            XCTAssertEqual(changed.isShielded, true, "a changed page is unknown until it is drawn")
            XCTAssertTrue(changed.asksAgain)
            try scene.showAsDrawn()
            XCTAssertTrue(list.isFlightLanding("send"))
            XCTAssertEqual(window.answer(scene, at: 0.12).isShielded, false)
        }
    }

    func testAFlightThatStartsAsksALedWindowAgain() throws {
        for isLed in [false, true] {
            let scene = try open(), window = Window()
            window.take(scene)
            window.perform {
                if isLed { XCTAssertNotNil(scene.window.leadPage()) }
                window.reasons = []
                XCTAssertTrue(scene["input"].launchFlight("send"))
                XCTAssertEqual(window.reasons.contains(61), isLed)
            }
        }
    }

    func testAShrinkingSnapshotGoesAfterItsLongestTrack() throws {
        let scene = try open(retainingPage: true)
        weak var picture: FlightPicture?
        XCTAssertTrue(scene["input"].launchFlight("send", parks: true, timeout: 0.1, drop: .shrink(to: 0.5, duration: 0.3, fadeDuration: 0.1)))
        picture = try XCTUnwrap(scene.window.flights).held.values.first
        scene.frame(0.11)
        _ = try shot { scene.frame(0.4) }
        XCTAssertNotNil(picture)
        XCTAssertEqual(try XCTUnwrap(scene.due), 0.41, accuracy: 1e-9)
        XCTAssertEqual(loom_host_page_pace(), 1.0 / 60, accuracy: 1e-8)
        scene.frame(0.42)
        XCTAssertNil(picture)
        XCTAssertTrue(scene.isAtRest)
    }

    func testAViewWithAMatrixLooksTheSameInTheAirAndAtRest() throws {
        func film(_ list: String, _ input: String, _ layout: String, flies: Bool, until end: Double) throws -> Data {
            try shot {
                guard let scene = try? self.open(list, input: input, layout: layout) else { return XCTFail(list) }
                if flies { XCTAssertTrue(scene["input"].launchFlight("send")) }
                scene["list"].runtime.set("rows", self.rows(1...2))
                for time in [0.1, 0.2, 0.4] where time <= end { scene.frame(time) }
                XCTAssertEqual(scene["list"].isFlightLanding("send"), flies && end < 0.4)
            }
        }
        func isClose(_ a: Data, _ b: Data) throws -> Bool {
            try zip(XCTUnwrap(TestPNG.decode(a)).rgba, XCTUnwrap(TestPNG.decode(b)).rgba).allSatisfy { abs(Int($0) - Int($1)) <= 4 }
        }
        func list(_ own: String = "", _ around: String = "") -> String {
            let look = "Text(\"Loom\").font(size: 20).padding(6).background(\"#0000ff\").cornerRadius(12)"
            return Self.list("ZStack(alignment: .topLeading) { \(look)\(own).flightTarget(\"send\", hold: 0.2) }.frame(width: 60, height: 40, alignment: .topLeading)\(around).margin(leading: 150, top: 120)")
        }
        for matrix in ["[4, 0, 0, 1, 40, 20]", "[1, 0, 0.5, 1, 40, 20]", "[0.8, 0.6, -0.6, 0.8, 60, 20]"] {
            let turn = ".transform(matrix: \(matrix))"
            let turned = Self.layout.replacingOccurrences(of: ".margin(top: top)", with: turn + ".margin(top: top)")
            let from = Self.layout.replacingOccurrences(of: "height: 60)", with: "height: 60)" + turn)
            for (name, list, input, layout) in [
                ("target", list(turn), Self.composer, Self.layout), ("container", list("", turn), Self.composer, Self.layout), ("document", list(), Self.composer, turned),
                ("source", list(), Self.composer.replacingOccurrences(of: ".margin(leading: 20", with: turn + ".margin(leading: 20"), Self.layout), ("source document", list(), Self.composer, from)
            ] {
                XCTAssertTrue((list + input + layout).contains(matrix), name)
                for end in [0.1, 0.2, 0.4] {
                    let flown = try film(list, input, layout, flies: true, until: end), rested = try film(list, input, layout, flies: false, until: end)
                    XCTAssertTrue(try flown == rested || isClose(flown, rested), "\(name) \(matrix) \(end)")
                }
            }
        }
    }

    func testAMatrixOfADocumentTurnsTheLandingAndOneOfTheSourceDoesNot() throws {
        let turn = ".transform(matrix: [0, 1, -1, 0, 0, 160])"
        func landing(_ input: String = Self.squareComposer, layout: String = Self.layout) throws -> (box: [Double?], width: UInt32, height: UInt32) {
            let scene = try open(input: input, layout: layout, retainingPage: true)
            XCTAssertTrue(scene["input"].launchFlight("send"))
            let picture = try XCTUnwrap(scene.window.flights?.held.values.first)
            for (x, y) in [(3, 3), (196, 3), (3, 36), (196, 36)] { XCTAssertEqual(try picturePixel(picture, x, y), [0, 0, 255, 255]) }
            showRows(2, in: scene, at: 0.1)
            return (numbers(landings(scene["list"]).first, "x", "y", "w", "h"), loom_image_width(picture.id), loom_image_height(picture.id))
        }
        let own = try landing(Self.squareComposer.replacingOccurrences(of: ".margin(leading: 20", with: turn + ".margin(leading: 20"))
        XCTAssertEqual(own.box, [-180, -130, 200, 40])
        XCTAssertEqual([own.width, own.height], [200, 40])
        XCTAssertEqual(try landing(layout: Self.layout.replacingOccurrences(of: "height: 60)", with: "height: 60)" + turn)).box, [-20, -130, 40, 200])
        XCTAssertEqual(try landing(layout: Self.layout.replacingOccurrences(of: ".margin(top: top)", with: ".transform(matrix: [0, 1, -1, 0, 0, 0]).margin(top: top)")).box, [-240, 90, 40, 200])
    }

    func testAFlightReachesADocumentInsideADocument() throws {
        let scene = try Scene(Self.layout.replacingOccurrences(of: "Media(\"list\")", with: "Media(\"outer\")"), [
            "outer": "ZStack(alignment: .topLeading) { Media(\"list\").frame(width: 400, height: 200).scale(0.5).anchor(.topLeading).margin(top: 20) }.frame(width: 400, height: 300, alignment: .topLeading)",
            "list": Self.history, "input": Self.composer
        ])
        scene.frame(0)
        launch(scene)
        XCTAssertEqual(numbers(landings(scene["list"]).first, "x", "y", "w", "h"), [-160, -260, 400, 80])
        XCTAssertTrue(scene.window.flights === scene.window.top.flights && scene["list"].flights == nil && scene["outer"].flights == nil)
    }

    func testAViewThatEntersOrLeavesDuringItsFlightIsDrawnOnce() throws {
        let fades = ".transition(\"fade/1/linear|fade/1/linear\")", list = Self.list("\(Self.target).margin(leading: 30, top: 20)\(fades)")
        let pictures = try [true, false].map { flies in
            let scene = try open(list)
            if flies { XCTAssertTrue(scene["input"].launchFlight("send")) }
            showRows(2, in: scene, at: 0.1)
            let entering = try shot { scene.frame(0.3) }
            XCTAssertEqual(scene["list"].isFlightLanding("send"), flies)
            showRows(1, in: scene, at: 0.35)
            let leaving = try shot { scene.frame(0.45) }
            XCTAssertEqual(scene["list"].hostedPage?.hasLeavingViews, true)
            XCTAssertFalse(scene["list"].isFlightLanding("send"))
            return [entering, leaving]
        }
        XCTAssertEqual(pictures[0], pictures[1])
        let input = "state typed = true\nZStack(alignment: .topLeading) { if typed { \(Self.source)\(fades).flightSource(\"send\") } }.frame(width: 400, height: 60, alignment: .topLeading)"
        for conceals in [true, false] {
            let scene = try open(input: input)
            XCTAssertTrue(scene["input"].launchFlight("send", conceals: conceals))
            scene["input"].runtime.set("typed", .bool(false))
            scene.frame(0.1)
            XCTAssertEqual(try shot { scene.frame(0.3) } == shot(of: Self.box("#0000ff", 200, 100, 130, 30)), conceals)
            XCTAssertEqual(scene["input"].hostedPage?.hasLeavingViews, true)
        }
    }

    func testThePointerAsksForAFrameOnlyWhenItChangesTheTargetInTheAir() throws {
        let target = Self.target.replacingOccurrences(of: ".fill(\"#0000ff\")", with: ".fill(\"#0000ff\").hoverColor(\"#00ff00\")")
        let runs = try [true, false].map { flies in
            let scene = try open(Self.list(target)), list = scene["list"]
            func asks(_ x: Double, _ y: Double) -> Bool {
                scene.window.hover(CGPoint(x: x, y: y), cause: .move)
                list.hover(CGPoint(x: x, y: y - 100), cause: .move)
                return scene.window.awaitsFrame || list.awaitsFrame
            }
            if flies { XCTAssertTrue(scene["input"].launchFlight("send")) }
            list.runtime.set("rows", rows(1...2))
            _ = asks(300, 250)
            let away = try shot { scene.frame(0.1) }
            XCTAssertEqual(list.isFlightLanding("send"), flies)
            XCTAssertFalse(asks(301, 250))
            XCTAssertEqual(scene.due, flies ? 0.6 : nil, "the end of the flight stays planned")
            XCTAssertTrue(asks(20, 120))
            let over = try shot { scene.frame(0.2) }
            XCTAssertNotEqual(over, away)
            XCTAssertFalse(asks(25, 120))
            XCTAssertEqual(try shot { scene.frame(0.61) }, over)
            XCTAssertTrue(scene.isAtRest)
            XCTAssertFalse(asks(26, 120))
            XCTAssertTrue(asks(300, 250))
            XCTAssertEqual(try shot { scene.frame(0.7) }, away)
            return [away, over]
        }
        XCTAssertEqual(runs[0], runs[1])
    }

    func testCancelAndReducedMotion() throws {
        let scene = try open(), input = scene["input"]
        XCTAssertFalse(input.launchFlight("missing"))
        XCTAssertNil(scene.window.flights)
        XCTAssertTrue(input.launchFlight("send", parks: true))
        input.cancelFlight("send", animated: false)
        XCTAssertFalse(input.isFlightPending("send"))
        scene.frame(0.1)
        XCTAssertTrue(scene.isAtRest)
        XCTAssertTrue(input.launchFlight("send"))
        XCTAssertTrue(input.launchFlight("send"))
        XCTAssertEqual(scene.window.flights?.held.count, 1, "a new flight replaces the one with its id")
        let direct = LoomFlightLaunch(id: "send", frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        let picture = try XCTUnwrap(FlightPicture.taken(of: try element("field", in: input), in: input))
        scene.window.openFlights().launch(direct, picture: picture, conceals: nil, from: input)
        scene.window.openFlights().launch(direct, picture: picture, conceals: nil, from: input)
        XCTAssertEqual(scene.window.flights?.held.count, 1)
        LoomStandardLibrary.reduceMotionOverride = true
        XCTAssertFalse(input.launchFlight("send"))
        XCTAssertFalse(input.isFlightPending("send"))
    }

    private static let covered = """
    ZStack(alignment: .topLeading) {
        Media("list").frame(width: 400, height: 300).margin(top: 100)
        Rect().fill("#00ff00").frame(width: 400, height: 200).margin(top: 60).opacity(shown ? 1 : 0)
        Media("input").frame(width: 400, height: 60)
    }.frame(width: 400, height: 400, alignment: .topLeading)
    """

    private static let placement = "import p2d\non place(x, y, angle) { p2d.place(\"box\", x, y, angle) }\n"

    func testTheSnapshotOfABodyHasTheWholeView() throws {
        let box = "Rect().fill(\"#ff0000\").frame(width: 200, height: 40).offset(x: 20, y: 10).body(.dynamic).id(\"box\").flightSource(\"send\")"
        for view in [box, box + ".keyframes(opacity: [1, 1], duration: 9)"] {
            let scene = try open(input: Self.placement + "Physics(gravity: [0, 0]) { \(view) }.frame(width: 400, height: 60)", retainingPage: true)
            XCTAssertTrue(scene["input"].send("place", [.int(230), .int(30), .int(30)]))
            XCTAssertTrue(scene["input"].launchFlight("send"))
            let picture = scene.window.flights?.held.values.first
            for (x, y) in [(3, 3), (196, 3), (3, 36), (196, 36)] { XCTAssertEqual(try picturePixel(picture, x, y), [0, 0, 255, 255], view) }
        }
    }

    func testTheSnapshotDoesNotSwallowAnEventOfATimer() throws {
        retainPageBetweenFrames()
        let timer = "state got = []\nZStack { FireTimer(deadline: 1015, timeout: 20).onChange { got = got + [newValue] }.frame(width: 50, height: 40) }.flightSource(\"send\")"
        let scene = try Scene(Self.layout, ["list": Self.history, "input": timer]), input = scene["input"]
        var now = 1000.0
        input.painter.wall = { now }
        scene.frame(0)
        XCTAssertEqual(input.runtime.value(of: "got"), .list([]))
        now = 1006
        XCTAssertTrue(input.launchFlight("send"))
        XCTAssertNotNil(scene.window.flights?.held.values.first)
        scene.frame(0.2)
        scene.frame(0.3)
        XCTAssertEqual(input.runtime.value(of: "got"), .list([.string("half")]))
    }

    func testAFlightLaunchedWhileAFrameIsDrawnShowsAtOnce() throws {
        func drawn(holding count: Int, _ launch: @escaping (Scene) -> Bool, _ change: @escaping (Scene) -> Void) throws -> Data {
            var launched: Bool?, held: Int?
            let picture = try shot {
                guard let scene = try? self.open(input: Self.squareComposer) else { return }
                let find = scene.window.embedded
                scene.window.embedded = { name in
                    if launched == nil { launched = launch(scene) }
                    return find?(name)
                }
                launched = nil
                change(scene)
                scene.frame(0.1)
                held = scene.window.flights?.held.count
            }
            XCTAssertEqual(launched, true)
            XCTAssertEqual(held, count, "only a flight that waits needs a snapshot")
            return picture
        }
        let red = Self.box("#ff0000", 20, 10, 200, 40), first = Self.box("#0000ff", 200, 100, 130, 30)
        let parked = try drawn(holding: 1, { $0["input"].launchFlight("send", snapshotFrame: CGRect(x: 40, y: 300, width: 200, height: 40), parks: true) }, { _ in })
        XCTAssertEqual(parked, try shot(of: first, red, Self.box("#ff0000", 40, 300, 200, 40)))
        let show: (Scene) -> Void = { $0["list"].runtime.set("rows", self.rows(2...2)) }, second = try shot(of: red, Self.box("#0000ff", 200, 100, 140, 30))
        XCTAssertEqual(try drawn(holding: 1, { $0["input"].launchFlight("send") }, show), second)
        XCTAssertEqual(try drawn(holding: 0, { scene in
            defer { show(scene) }
            return scene["input"].launchFlight("send")
        }, { _ in }), second)
    }

    private static let scrolled = """
    state rows = [1]
    ScrollView {
        List(spacing: 0) {
            for k in rows key k {
                ZStack(alignment: .topLeading) { Image("peer:\\(k)").frame(width: 120, height: 80).offset(x: 200, y: 10).id("photo\\(k)") }
                    .frame(height: k == 5 ? 200 : 72).fillWidth().flightTarget(k == 5 ? "send" : "", hold: 0.2, content: [200, 10, 120, 80], standIn: true).id("row\\(k)")
            }
        }
    }.fillWidth().fillHeight().id("scroll")
    """

    func testARowThatIsNotWholeWaitsUntilItIsScrolledIntoView() throws {
        let scene = try open(Self.scrolled), list = scene["list"]
        launch(scene, 5)
        XCTAssertTrue(list.isFlightPending("send"))
        let scroll = try element("scroll", in: list)
        list.scroll(scroll, to: scroll.maxScrollOffset)
        scene.frame(0.2)
        XCTAssertTrue(list.isFlightLanding("send"))
        list.scroll(scroll, to: 0)
        showRows(4, in: scene, at: 0.3)
        XCTAssertFalse(list.isFlightLanding("send"), "a target that is gone ends its flight")
        scene.frame(0.36)
        XCTAssertTrue(scene.isAtRest)
    }

    func testATargetCutByTheWindowAroundItsDocumentWaits() throws {
        let scene = try open(layout: """
        state top = 200
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { Media("list").frame(width: 400, height: 300).margin(top: top) }.frame(width: 400, height: 250, alignment: .topLeading).clip()
            Media("input").frame(width: 400, height: 60)
        }.frame(width: 400, height: 400, alignment: .topLeading)
        """), list = scene["list"]
        XCTAssertEqual(list.visibleRect, CGRect(x: 0, y: 0, width: 400, height: 50))
        launch(scene)
        XCTAssertTrue(list.isFlightPending("send"))
        scene.window.runtime.set("top", .int(100))
        scene.frame(0.2)
        XCTAssertTrue(list.isFlightLanding("send"))
        XCTAssertEqual(numbers(landings(list).first, "x", "y"), [-180, -130])
    }

    func testAnImageThatChangesItsNameKeepsTheSnapshotUntilItHasPixels() throws {
        let id = loom_image_create()
        defer { loom_image_close(id) }
        func fly(renamed: Bool, picture: HostPicture? = nil) throws -> Scene {
            let scene = try open("state photo = \"peer:a\"\n" + Self.list("ZStack { Image(photo).frame(width: 50, height: 40) }.frame(width: 50, height: 40).flightTarget(\"send\", hold: 0.2, standIn: true)"), input: Self.squareComposer, retainingPage: true)
            scene["list"].images.host = { name, _ in name == "peer:b" ? picture : nil }
            XCTAssertTrue(scene["input"].launchFlight("send", timeout: 5))
            showRows(2, in: scene, at: 0.1)
            if renamed { scene["list"].runtime.set("photo", .string("peer:b")) }
            return scene
        }
        let scene = try fly(renamed: true, picture: HostPicture(id: id))
        scene.frame(0.2)
        XCTAssertEqual(scene.window.flights?.held.count, 1)
        XCTAssertTrue(loom_image_show(id, 1, 1, [0, 0, 255, 255], 4))
        scene.frame(0.4)
        XCTAssertEqual(scene.painterWake, 1.0 / 60, "the snapshot fades")
        scene.frame(0.51)
        XCTAssertTrue(scene.isAtRest)
        let same = try fly(renamed: false), covered = try shot { same.frame(0.12) }
        let renamed = try fly(renamed: true)
        XCTAssertEqual(try shot { renamed.frame(0.12) }, covered)
    }

    func testOnlyAPictureThatLoadsIsCoveredByTheSnapshot() throws {
        let folder = try temporaryFolder()
        try Data("<svg width=\"20\" height=\"20\"><rect width=\"20\" height=\"20\" fill=\"#00aa44\"/></svg>".utf8).write(to: folder.appendingPathComponent("tick.svg"))
        let images = try Images(icons: folder, media: nil), size = CGSize(width: 20, height: 20)
        images.host = { name, _ in name == "avatar" ? HostPicture(id: 1) : nil }
        XCTAssertEqual(["tick", "avatar", "peer:1", ""].map { images.standIn(for: $0, size) != 0 }, [false, true, true, false])
    }

    func testADocumentThatIsNotInTheWindowLaunchesNothing() throws {
        let scene = try Scene("state shown = true\nZStack { if shown { Media(\"outer\").frame(width: 400, height: 60) } }", [
            "outer": "ZStack { Media(\"input\").frame(width: 400, height: 60) }", "input": Self.composer
        ]), input = scene["input"]
        XCTAssertFalse(input.launchFlight("send"), "no frame has shown it")
        scene.frame(0)
        XCTAssertTrue(input.launchFlight("send", timeout: 0.05))
        scene.window.runtime.set("shown", .bool(false))
        scene.frame(0.1)
        XCTAssertFalse(input.launchFlight("send"), "the document around it is gone")
        scene.window.runtime.set("shown", .bool(true))
        scene.frame(0.2)
        XCTAssertTrue(input.launchFlight("send"))
    }

    func testAFlightShowsItsSourceAgainOnlyWhileTheSourceIsThere() throws {
        let screen = try Self.document("Rect()"), flights = Flights(), kept = LoomHostView()
        weak var gone: LoomHostView?
        func launch(_ id: String, from view: LoomHostView) {
            let launch = LoomFlightLaunch(id: id, frame: CGRect(x: 0, y: 0, width: 10, height: 10), conceals: view.layer)
            XCTAssertTrue(flights.launch(launch, picture: nil, conceals: nil, from: screen))
            XCTAssertTrue(view.isHidden)
        }
        func launchFromAClosingView() {
            let view = LoomHostView()
            launch("closing", from: view)
            gone = view
        }
        launch("kept", from: kept)
        launchFromAClosingView()
        XCTAssertNil(gone)
        flights.end()
        XCTAssertTrue(flights.isIdle)
        XCTAssertFalse(kept.isHidden)
    }

    func testAPhotoInTheAirOutlivesTheDocumentItCameFrom() throws {
        let folder = try temporaryFolder()
        let devkit = (0..<4).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
        let sample = devkit.appendingPathComponent("media/fixtures/sample.png"), page = folder.appendingPathComponent("card.loom")
        try FileManager.default.copyItem(at: sample, to: folder.appendingPathComponent("photo.png"))
        try #"{"photo": "photo.png"}"#.write(to: folder.appendingPathComponent("media.json"), atomically: true, encoding: .utf8)
        try """
        ZStack(alignment: .topLeading) { Image("photo").frame(width: 200, height: 40).flightSource("send") }
        """.write(to: page, atomically: true, encoding: .utf8)
        func film(lands: Bool, keepsPhoto: Bool, flies: Bool = true) throws -> Data {
            closeWindow()
            let layout = Self.layout.replacingOccurrences(of: "if composer {", with: "if composer { Media(\"card\").frame(width: 300, height: 100) }\n    if false {")
            let scene = try open(Self.scrolled.replacingOccurrences(of: "k == 5", with: "k == 2"), layout: layout), list = scene["list"], embedded = scene.window.embedded
            var content: Screen? = try Screen(Options([page.path, "--media", folder.appendingPathComponent("media.json").path]))
            var opened: [UInt32] = [], closed: [UInt32] = [], filled: [UInt32] = [], kept: Images?
            content?.clock.uptime = { 0 }
            content?.images.close = { closed.append($0); loom_image_close($0) }
            weak var card = content
            scene.window.embedded = { $0 == "card" ? content : embedded?($0) }
            scene.frame(0)
            let deadline = Date(timeIntervalSinceNow: 20)
            var time = 1.0, steps = 0
            let picture = try shot(advance: { _ in
                if let page = content {
                    opened = Array(page.images.handles.values)
                    guard opened.contains(where: loom_image_visible) else { return Date() < deadline }
                    if flies { XCTAssertTrue(page.launchFlight("send", parks: true)) }
                    if keepsPhoto { kept = page.images }
                    scene.window.runtime.set("composer", .bool(false))
                    content = nil
                }
                steps += 1
                time = 1 + Double(steps) * 0.15
                if steps == 4 {
                    XCTAssertNil(card)
                    XCTAssertEqual(closed, keepsPhoto ? [] : opened)
                    filled = (0..<4).map { _ in loom_image_create() }
                    for id in filled { XCTAssertTrue(loom_image_show(id, 1, 1, [0, 255, 0, 255], 4)) }
                }
                if steps == 5, lands { list.runtime.set("rows", self.rows(1...2)) }
                return steps < 7
            }) { scene.frame(time) }
            XCTAssertEqual(steps, 7)
            XCTAssertEqual(scene.window.top.flights?.isLanding("send") ?? false, lands && flies)
            withExtendedLifetime(kept) {}
            return picture
        }
        for lands in [false, true] {
            let photo = try film(lands: lands, keepsPhoto: true)
            XCTAssertEqual(try film(lands: lands, keepsPhoto: false), photo)
            XCTAssertNotEqual(try film(lands: lands, keepsPhoto: true, flies: false), photo)
        }
    }

    func testATargetOfADocumentNotYetDrawnInThisFrameIsKnown() throws {
        let scene = try open(layout: Self.layout.replacingOccurrences(of: "ZStack(alignment: .topLeading) {\n", with: "ZStack(alignment: .topLeading) {\n    Media(\"starter\").frame(width: 1, height: 1)\n"))
        let starter = try Self.document("state go = 0\nZStack { if go { Rect().onAppear { emit(\"launch\") } } }")
        let embedded = scene.window.embedded
        scene.window.embedded = { $0 == "starter" ? starter : embedded?($0) }
        var launched: Bool?
        starter.hear { _, _ in launched = scene["input"].launchFlight("send") }
        scene.frame(0.1)
        starter.runtime.set("go", .int(1))
        scene.frame(0.2)
        for step in 1...5 where launched == nil {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            scene.frame(0.2 + Double(step) / 100)
        }
        XCTAssertEqual(launched, true)
        scene.frame(0.3)
        XCTAssertTrue(landings(scene["list"]).isEmpty)
        XCTAssertTrue(scene["list"].isFlightPending("send"))
    }

    func testADocumentWithoutAFlightKeepsNothing() throws {
        let scene = try open()
        showRows(2, in: scene, at: 0.1)
        for screen in [scene.window, scene["list"], scene["input"]] {
            XCTAssertNil(screen.flights)
            XCTAssertNil(screen.painter.flights)
            XCTAssertFalse(screen.isFlightPending("send") || screen.isFlightLanding("send"))
        }
        XCTAssertTrue(landings(scene["list"]).isEmpty)
        XCTAssertTrue(scene.isAtRest)
    }

    func testDocumentsForgetAFlightThatIsOver() throws {
        let scene = try open()
        launch(scene)
        XCTAssertNotNil(scene["list"].painter.flights)
        scene.frame(0.31)
        XCTAssertNil(scene["list"].painter.flights)
    }

    func testAClosedWindowReleasesItsFlights() throws {
        weak var picture: FlightPicture?
        weak var flights: Flights?
        do {
            let scene = try open(retainingPage: true)
            XCTAssertTrue(scene["input"].launchFlight("send", parks: true))
            flights = scene.window.flights
            picture = flights?.held.values.first
            XCTAssertNotNil(picture)
            Desktop.screen = nil
        }
        XCTAssertNil(flights)
        XCTAssertNil(picture)
    }

    func testAFlightOfAClosedWindowKeepsThePicturesOfTheNextWindow() throws {
        var old: FlightPicture?
        _ = try shot {
            guard old == nil, let scene = try? self.open() else { return }
            XCTAssertTrue(scene["input"].launchFlight("send"))
            old = scene.window.flights?.held.values.first
        }
        closeWindow()
        weak var released = old
        let last = try XCTUnwrap(old).id
        var next: [UInt32] = []
        _ = try shot {
            guard next.isEmpty else { return }
            next = (0..<last).map { _ in loom_image_create() }
            for id in next { XCTAssertTrue(loom_image_show(id, 1, 1, [0, 255, 0, 255], 4)) }
            old = nil
            XCTAssertNil(released)
            XCTAssertEqual(next.filter(loom_image_visible), next)
        }
        XCTAssertTrue(next.contains(last))
    }

    func testSecondaryWindowLaunchesAFlightWhenAnotherWindowIsCurrent() throws {
        let first = try open(), second = try open()
        Desktop.screen = first.window
        let extra = Desktop.makeWindow { $0.screen = second.window }
        defer { Desktop.windows[extra.id] = nil }
        XCTAssertTrue(Desktop.window === Desktop.main)
        XCTAssertTrue(second["input"].isInWindow)
        XCTAssertTrue(second["input"].launchFlight("send"))
        XCTAssertTrue(second["list"].isFlightPending("send"))
        XCTAssertFalse(first["list"].isFlightPending("send"))
        for scene in [first, second] { scene["list"].runtime.set("rows", rows(1...2)) }
        first.frame(0.1)
        second.frame(0.1)
        XCTAssertTrue(landings(first["list"]).isEmpty)
        XCTAssertEqual(landings(second["list"]).count, 1)
        XCTAssertNil(first.window.flights)
    }

    func testANewRowCatchingAFlightCancelsItsRowMovesEntrance() throws {
        let animated = "meta structuralAnimation = 0.4\n" + Self.history
        let scene = try open(animated), list = scene["list"]
        launch(scene)
        let row = try element("row2", in: list)
        XCTAssertTrue(list.isFlightLanding("send"))
        XCTAssertNil(list.painter.rowMoves.pose(of: row, at: list.clock.now))
        scene.frame(0.35)
        XCTAssertFalse(list.isFlightLanding("send"))
        XCTAssertTrue(scene["input"].launchFlight("send"))
        list.runtime.set("rows", rows(1...3))
        _ = list.session.layout(in: list.size)
        let third = try element("row3", in: list)
        list.moveRow(third, by: CGPoint(x: 0, y: 30), fades: true, from: 10, duration: 0.4, curve: "linear")
        XCTAssertNotNil(list.painter.rowMoves.pose(of: third, at: list.clock.now))
        scene.frame(0.45)
        XCTAssertTrue(list.isFlightLanding("send"))
        XCTAssertNil(list.painter.rowMoves.pose(of: third, at: list.clock.now))
    }
}

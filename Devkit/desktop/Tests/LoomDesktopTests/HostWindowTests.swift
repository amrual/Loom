import LoomCompiler
import LoomCore
import XCTest
@testable import LoomDesktop
@testable import LoomRenderer

final class HostWindowTests: DocumentsCase {
    override func setUpWithError() throws {
        try super.setUpWithError()
        size = CGSize(width: 400, height: 300)
        try write("page", #"""
        title "Page"
        state count = 0
        VStack(alignment: .leading) {
            Button("Count") { count += 1 }.id("count")
            if count > 0 { Rect().frame(width: 20, height: 20).flightTarget("box", hold: 5) }
        }
        """#)
        try write("second", #"""
        title "Second"
        state count = 0
        VStack(alignment: .leading) {
            Button("Count") { count += 1 }.id("count")
            Button("Fly") { emit("launchFlight", "box", ["timeout": 9]) }.id("fly").flightSource("box")
            if count > 0 { Rect().frame(width: 20, height: 20).flightTarget("box", hold: 5) }
        }
        """#)
        time = 1
        addTeardownBlock { [retitle = Desktop.retitle] in Desktop.retitle = retitle }
        Desktop.screen = try Desktop.start(with: Screen(Options([path("page")])))
        draw()
    }

    private func count() -> Int? { page?.runtime.value(of: "count")?.asInt }

    private func open() throws -> HostWindow {
        let made = try Desktop.makeWindow { $0.screen = try Desktop.start(with: Screen(Options([path("second")]))) }
        made.perform { draw() }
        return made
    }

    func testClicksStayInTheirWindow() throws {
        let second = try open()
        try second.perform {
            try tap("count")
            try tap("count")
            XCTAssertEqual(count(), 2)
        }
        XCTAssertEqual(count(), 0)
        try tap("count")
        XCTAssertEqual(count(), 1)
        XCTAssertEqual(second.perform(count), 2)
    }

    func testTheSizeOfAWindowIsItsOwn() throws {
        let second = try open()
        second.perform { frame(200, 150, 2, 1) }
        XCTAssertEqual(Desktop.window.size, CGSize(width: 400, height: 300))
        XCTAssertEqual(second.size, CGSize(width: 200, height: 150))
    }

    func testTheTitleFollowsTheScreenAfterTheWindowOpened() throws {
        var titles: [String] = []
        Desktop.retitle = { titles.append("\(Desktop.window.id) \($0)") }
        let second = try open()
        XCTAssertEqual(titles, [])
        let other = try Screen(document: LoomCompiler.compile("Text(\"\")"), title: "Other", size: CGSize(width: 100, height: 100), state: [:])
        second.perform { Desktop.screen = other }
        XCTAssertEqual(titles, ["\(second.id) Other"])
    }

    func testAViewFliesOnlyInsideItsWindow() throws {
        let second = try open()
        try second.perform { try tap("fly") }
        XCTAssertEqual(second.screen?.isFlightPending("box"), true)
        try tap("count")
        XCTAssertNil(Desktop.main.flights)
        XCTAssertEqual(second.screen?.isFlightPending("box"), true)
        try second.perform { try tap("count") }
        XCTAssertEqual(second.screen?.isFlightLanding("box"), true)
        XCTAssertNil(Desktop.main.flights)
    }

    func testAWindowThatClosesEndsItsFlights() throws {
        for lands in [false, true] {
            let second = try open(), screen = try XCTUnwrap(second.screen)
            try second.perform {
                try tap("fly")
                if lands { try tap("count") }
            }
            let flights = try XCTUnwrap(second.flights)
            XCTAssertFalse(flights.isIdle)
            second.ended()
            Desktop.windows[second.id] = nil
            XCTAssertTrue(flights.isIdle)
            XCTAssertTrue(flights.held.isEmpty)
            XCTAssertNil(flights.next)
            XCTAssertFalse(screen.isFlightPending("box") || screen.isFlightLanding("box"))
            XCTAssertTrue(second.shown.isEmpty)
        }
    }

    func testALateEventOfADocumentReachesItsOwnWindow() throws {
        let second = try open(), document = try XCTUnwrap(second.document)
        XCTAssertEqual(document.emitted?("launchFlight", [.string("box")]), true)
        XCTAssertEqual(second.screen?.isFlightPending("box"), true)
        XCTAssertNil(Desktop.main.flights)
        XCTAssertTrue(Desktop.window === Desktop.main)
    }

    func testAHeldReturnKeyStaysInItsWindow() throws {
        try write("page", "meta returnKey = \"send\"\nstate sent = 0\non send() { sent = sent + 1 }\nText(\"Page\")")
        func sent() -> Int? { page?.runtime.value(of: "sent")?.asInt }
        try start()
        let second = try Desktop.makeWindow { $0.screen = try Desktop.start(with: Screen(Options([path("page")]))) }
        second.perform { draw() }
        try press("enter")
        XCTAssertEqual(sent(), 1)
        try second.perform {
            try press("enter", 32)
            XCTAssertEqual(sent(), 0)
            try press("enter")
            XCTAssertEqual(sent(), 1)
        }
    }

    func testKeysHeldInOneWindowAreTypedThere() throws {
        try write("page", "meta returnKey = \"send\"\nstate sent = 0\non send() { sent = sent + 1 }\nText(\"Page\")")
        func sent() -> Int? { page?.runtime.value(of: "sent")?.asInt }
        try start()
        let second = try Desktop.makeWindow { $0.screen = try Desktop.start(with: Screen(Options([path("page")]))) }
        second.perform { draw() }
        let hold = LoomTypingHold()
        try press("enter")
        second.perform {
            hold.end(opened: true)
            XCTAssertEqual(sent(), 0)
        }
        XCTAssertEqual(sent(), 1)
        let closed = LoomTypingHold()
        try second.perform { try press("enter") }
        Desktop.windows[second.id] = nil
        closed.end(opened: true)
        XCTAssertEqual(sent(), 1)
    }

    func testReturnRunsTheReturnKeyUnlessAFieldTakesIt() throws {
        try write("page", """
        meta returnKey = "send"
        state sent = 0
        state text = ""
        on send() { sent = sent + 1 }
        VStack(spacing: 0) {
            TextField("Text", text: $text).id("plain").frame(width: 200, height: 30)
            TextField("Text", text: $text).onTap { sent = 10 }.id("own").frame(width: 200, height: 30)
        }
        """)
        try start()
        for (field, sent) in [(nil, 1), ("plain", 2), ("own", 10)] as [(String?, Int)] {
            if let field { try tap(field) }
            try press("enter")
            XCTAssertEqual(page?.runtime.value(of: "sent"), .int(sent))
        }
    }

    func testADocumentCanOpenWithoutTheFocus() throws {
        for accepts in [true, false] {
            try write("page", "meta acceptsFocus = \(accepts)\nstate text = \"\"\nTextField(\"Text\", text: $text).id(\"field\").frame(width: 200, height: 30)")
            try start()
            try tap("field")
            XCTAssertEqual(page?.holdsKeyboard, accepts)
            XCTAssertEqual(page?.focus(on: "field"), true)
        }
    }

    func testAPageKeepsTheExactColorOfItsBackground() throws {
        try write("plain", "title \"Plain\"\nmeta background = \"#efeff3\"\nSpacer()")
        try write("alone", "meta background = \"#efeff3\"\nSpacer()")
        for name in ["plain", "alone"] {
            let picture = try XCTUnwrap(TestPNG.decode(try shot(name))), color = picture.rgb(20, 400)
            XCTAssertEqual([color.r, color.g, color.b], [239, 239, 243], name)
        }
    }

    private func landing(_ document: Screen?, _ keys: String...) -> [Double?] {
        let fields = document?.runtime.value(of: "arrival")?.fields
        return keys.map { fields?[$0]?.asDouble }
    }

    func testADocumentLaunchesAFlightWithAnEvent() throws {
        LoomStandardLibrary.reduceMotionOverride = false
        try write("page", """
        state arrival = nil
        state rows = []
        ZStack(alignment: .topLeading) {
            for m in slice(rows, 0, 20) key m.id {
                Rect().frame(width: m.w, height: 32).margin(leading: 200, top: 100).flightTarget("send", hold: 0.3).onFlight { arrival = mergeRecord(landing, ["k": m.id]) }
            }
            Rect().frame(width: 120, height: 40).cornerRadius(8).margin(leading: 20, top: 200).flightSource("send")
                .onTap { emit("launchFlight", "send", ["parks": true]); rows = rows + [["id": 7, "w": 140]] }.id("send")
            Rect().frame(width: 40, height: 40).margin(leading: 20, top: 250).onTap { emit("launchFlight", "send", ["timeout": 5]) }.id("wait")
            Rect().frame(width: 40, height: 40).margin(leading: 80, top: 250).onTap { emit("launchFlight", "missing") }.id("miss")
        }.fillWidth().fillHeight()
        """)
        try start()
        try tap("miss")
        XCTAssertNil(page?.flights)
        try tap("send")
        XCTAssertEqual(landing(page, "k", "x", "y", "w", "h", "r"), [7, -180, 100, 120, 40, 8])
        XCTAssertEqual(page?.isFlightLanding("send"), true)
        draw(after: 0.4)
        XCTAssertEqual(page?.isFlightLanding("send"), false)
        try tap("wait")
        draw(after: 2)
        XCTAssertEqual(page?.isFlightPending("send"), true)
        draw(after: 4)
        XCTAssertEqual(page?.isFlightPending("send"), false)
    }
}

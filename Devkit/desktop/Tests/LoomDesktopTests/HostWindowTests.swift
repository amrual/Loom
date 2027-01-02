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
            Rect().frame(width: 20, height: 20).flightSource("box")
            if count > 0 { Rect().frame(width: 20, height: 20).flightTarget("box", hold: 5) }
        }
        """#)
        time = 1
        addTeardownBlock { [retitle = Desktop.retitle] in Desktop.retitle = retitle }
        Desktop.screen = try Desktop.open(Screen(Options([path("page")])))
        draw()
    }

    private func count() -> Int? { page?.runtime.value(of: "count")?.asInt }

    private func fly() { XCTAssertEqual(page?.launchFlight("box", timeout: 9), true) }

    private func open() throws -> HostWindow {
        let made = try Desktop.makeWindow { $0.screen = try Desktop.open(Screen(Options([path("second")]))) }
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
        second.perform(fly)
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
                fly()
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
            XCTAssertNil(second.screen)
        }
    }

    private func sent() -> Int? { page?.runtime.value(of: "text")?.text.count }

    private func openLines() throws -> HostWindow {
        try write("page", "state text = \"\"\nTextField(\"Text\", text: $text).lineLimit(4).id(\"field\").frame(width: 200, height: 90)")
        try start()
        try tap("field")
        let second = try Desktop.makeWindow { $0.screen = try Desktop.open(Screen(Options([path("page")]))) }
        try second.perform {
            draw()
            try tap("field")
        }
        return second
    }

    func testAHeldReturnKeyStaysInItsWindow() throws {
        let second = try openLines()
        func takes() -> Bool { offered([2, 0, 33, 0, 0, 0] + Array("enter".utf8)).flags & 1 != 0 }
        try press("enter", 1)
        XCTAssertEqual(sent(), 1)
        XCTAssertFalse(takes())
        try second.perform {
            XCTAssertTrue(takes())
            XCTAssertEqual(sent(), 0)
            try press("enter", 1)
            XCTAssertEqual(sent(), 1)
        }
    }

    func testKeysHeldInOneWindowAreTypedThere() throws {
        let second = try openLines()
        let hold = LoomTypingHold()
        try press("enter", 1)
        second.perform {
            hold.end(opened: true)
            XCTAssertEqual(sent(), 0)
        }
        XCTAssertEqual(sent(), 1)
        let closed = LoomTypingHold()
        try second.perform { try press("enter", 1) }
        Desktop.windows[second.id] = nil
        closed.end(opened: true)
        XCTAssertEqual(sent(), 1)
    }

    func testAPageKeepsTheExactColorOfItsBackground() throws {
        try write("plain", "title \"Plain\"\nmeta background = \"#efeff3\"\nSpacer()")
        try write("alone", "meta background = \"#efeff3\"\nSpacer()")
        for name in ["plain", "alone"] {
            let picture = try XCTUnwrap(TestPNG.decode(try shot(name))), color = picture.rgb(20, 400)
            XCTAssertEqual([color.r, color.g, color.b], [239, 239, 243], name)
        }
    }
}

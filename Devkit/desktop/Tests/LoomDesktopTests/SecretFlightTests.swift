@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCore
import XCTest

final class SecretFlightTests: DesktopTextTestCase {
    func testCaptureFollowsTheLastShownFrame() throws {
        let ahead = Desktop.ahead
        defer { Desktop.ahead = ahead }
        for mode in ["route", "child", "closed", "slide", "flight"] {
            let flying = mode == "flight", child = mode == "child" || mode == "closed"
            let text = #"Text("").secretText("code")"#
            let source = #"Rect().frame(width: 100, height: 40).flightSource("back")"#
            let landing = #"ZStack { Rect().frame(width: 100, height: 40).flightTarget("back", hold: 1) \#(text) }.aboveNatives().offset(y: 80)"#
            let page = #"VStack { \#(text) }.fillWidth().fillHeight().transition("|slideLeft/1/linear")"#
            let media = #"Media("route").frame(width: 100, height: 100).id("public")"#
            let screen = try open("state on = \(!flying)\nZStack { \(source) if on { \(child ? media : flying ? landing : mode == "slide" ? page : text) } \(mode == "route" ? media : "") }.fillWidth().fillHeight()")
            let route = try make("state on = true\nZStack { if on { \(child ? text : "Text(\"Public\")") } }.fillWidth().fillHeight()")
            let owner = child ? route : screen
            var permitted: [Bool] = []
            screen.embedded = { [unowned screen] _ in
                permitted.append(screen.permitsCapture)
                return route
            }
            Desktop.screen = screen
            defer { Desktop.endDocuments() }
            stageFrames(size, step: 0)
            if flying {
                XCTAssertTrue(screen.launchFlight("back"))
                screen.show(["on": .bool(true)])
            }
            owner.setSecretText("a1234", for: "code")
            stageFrames(size, step: 0.1)
            let held = try XCTUnwrap(owner.privateBlocks.first, mode)
            if mode == "slide" {
                screen.show(["on": .bool(false)])
                stageFrames(size, step: 1)
            }
            if mode == "slide" || flying {
                Desktop.nextFrame = screen.clock.advanced + 0.99
                stageFrames(size, step: 0)
                XCTAssertTrue(flying ? screen.isFlightLanding("back") : screen.hostedPage?.hasLeavingViews == true)
                XCTAssertGreaterThan(loom_text_ascent(held), 0, mode)
                if flying { XCTAssertFalse(owner.privateBlocks.isEmpty) }
            }
            XCTAssertFalse(screen.canCapture(screen.runtime.root), mode)
            owner.setSecretText(nil, for: "code")
            (mode == "closed" ? screen : owner).show(["on": .bool(false)])
            XCTAssertFalse(screen.canCapture(screen.runtime.root), mode)
            if mode == "route" {
                let publicView = try element(screen, "public")
                screen.painter.presentedElements = { [publicView] }
                screen.frame(size, scale: 1, time: screen.clock.advanced, on: Canvas(t: .scale(2, 1)))
                XCTAssertFalse(screen.drawsRustPage)
                XCTAssertTrue(screen.showsGuarded && !screen.permitsCapture)
                permitted.removeAll()
            }
            let previous = route.frameNumber
            Desktop.nextFrame = screen.clock.advanced + 0.02
            stageFrames(size, step: 0)
            XCTAssertTrue(screen.canCapture(screen.runtime.root) && !screen.showsGuarded, mode)
            if child { XCTAssertEqual(route.frameNumber == previous, mode == "closed") }
            if mode == "route" { XCTAssertEqual(permitted, [false]) }
        }
    }
}

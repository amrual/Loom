import AppKit
import Loom2D
import LoomCompiler
import LoomCore
import LoomTools
import XCTest
@testable import LoomUI

final class MessageFinderTests: XCTestCase {
    private let messages = LoomHostProfile.current.tooling.galleryMessages.name

    private func makeGame(fixtures: Bool = true, configure: (inout LoomEditorConfiguration) -> Void = { _ in }) throws -> LoomMacPageView {
        _ = NSApplication.shared
        Loom2D.install()
        let page = try XCTUnwrap(GalleryFixtures.page("game-message-finder"))
        XCTAssertEqual(page.section, "Games")
        XCTAssertNotNil(page.images[LoomGallery.messageFinderMaskName])
        let context = LoomUIContext(theme: .light, localize: { $0 })
        var config = LoomGallery.configuration(page, context: context, prelude: nil, completion: LoomCompletionData())
        if fixtures {
            let path = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
                .appendingPathComponent("../Fixtures/demos/message-finder.loom")
            config.initialState = try LoomScenarioFile.load(beside: path).resolve(nil).state
        }
        configure(&config)
        let document = try LoomCompiler.compile(config.source, libraries: config.context.libraries)
        let view = LoomMacPageView.chrome(document, context: config.context, state: config.initialState, frame: CGRect(x: 0, y: 0, width: 400, height: 600))
        view.updateNow()
        return view
    }

    private func waitForSearch(_ started: () -> Bool) {
        let deadline = Date(timeIntervalSinceNow: 2)
        while !started(), Date() < deadline {
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.02))
        }
    }

    func testSamplesAreOptIn() throws {
        let view = try makeGame(fixtures: false)
        XCTAssertEqual(view.runtime.value(of: "messages"), .list([]))
    }

    func testDebouncedRemoteSearchFallbackAndOpeningMessage() throws {
        let local: Value = ["id": "message:0:9:0:20", "text": "Local meeting notes"]
        let remote: Value = ["id": "message:2:50:0:73", "threadId": "102", "text": "A result from the server",
                             "author": ["id": "peer:0:9", "title": "Avery Chen", "initials": "AC"], "timestamp": 1795342800]
        var delays: [LoomCall] = []
        var requests: [(String, LoomCall)] = []
        var opened: [Value] = []
        let view = try makeGame(fixtures: false) { config in
            config.initialState["liveSearch"] = true
            config.context.libraries.implementSource(messages + ".messages.recent") { _, _, update in
                update(.list([local]))
                return {}
            }
            config.context.libraries.implementAsync("time.sleep") { arguments, call in
                XCTAssertEqual(arguments, [.int(250)])
                delays.append(call)
            }
            config.context.libraries.implementAsync(messages + ".messages.search") { arguments, call in
                requests.append((arguments[1].text, call))
            }
            config.context.libraries.implementAction("finder.open") { arguments, _ in opened = arguments }
        }
        advance(view, until: { view.runtime.value(of: "settled") == true })

        try search("draft", in: view)
        try search("meeting", in: view)
        XCTAssertTrue(requests.isEmpty)
        XCTAssertEqual(view.runtime.value(of: "wanted"), .int(0))
        XCTAssertEqual(delays.count, 2)
        let supersededDelay = try XCTUnwrap(delays.first)
        XCTAssertTrue(supersededDelay.isCancelled)
        supersededDelay.reply(true)
        try XCTUnwrap(delays.last).reply(true)
        waitForSearch { requests.count >= 1 }
        XCTAssertEqual(requests.map(\.0), ["meeting"])
        try XCTUnwrap(requests.last).1.fail("network unavailable")
        advance(view, until: { self.phase(view) == "show" })
        XCTAssertEqual(view.visualStyle(ofElement: "finder.message")?.text, "Local meeting notes")

        try search("previous", in: view)
        try XCTUnwrap(delays.last).reply(true)
        waitForSearch { requests.count >= 2 }
        let previous = try XCTUnwrap(requests.last).1
        try search("result", in: view)
        XCTAssertTrue(previous.isCancelled)
        previous.reply(["messages": .list([local])])
        try XCTUnwrap(delays.last).reply(true)
        waitForSearch { requests.count >= 3 }
        XCTAssertEqual(requests.map(\.0), ["meeting", "previous", "result"])
        try XCTUnwrap(requests.last).1.reply(["messages": .list([remote])])
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.02))
        advance(view, until: { self.phase(view) == "show" && view.runtime.value(of: "held") == .int(40) })
        XCTAssertEqual(view.visualStyle(ofElement: "finder.message")?.text, "A result from the server")
        XCTAssertEqual(view.visualStyle(ofElement: "finder.sender")?.text, "Avery Chen")
        XCTAssertEqual(view.visualStyle(ofElement: "finder.avatar")?.text, "AC")
        XCTAssertFalse(try XCTUnwrap(view.visualStyle(ofElement: "finder.time")).text.isEmpty)

        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        defer { window.close() }
        view.updateNow()
        let rect = try XCTUnwrap(view.pageRect(id: "finder.placard"))
        let point = view.convert(CGPoint(x: rect.midX, y: rect.midY), to: nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: 0,
                                                        windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
            if type == .leftMouseDown { view.mouseDown(with: event) } else { view.mouseUp(with: event) }
        }
        XCTAssertEqual(opened, ["message:2:50:0:73", "102"])
    }

    func testVisibilityChangeClearsHeldMessageAndCancelsSearch() throws {
        let message: Value = ["id": "message:0:9:0:20", "text": "A message in the pile"]
        var publish: ((Value) -> Void)?
        var request: LoomCall?
        let view = try makeGame(fixtures: false) { config in
            config.initialState["liveSearch"] = true
            config.context.libraries.implementSource(messages + ".messages.recent") { _, _, update in
                publish = update
                update(["status": "suspended"])
                return {}
            }
            config.context.libraries.implementAsync(messages + ".messages.search") { _, call in request = call }
        }
        XCTAssertEqual(phase(view), "idle")
        try XCTUnwrap(publish)(.list([message]))
        view.updateNow()
        advance(view, until: { view.runtime.value(of: "settled") == true })
        try search("pile", in: view)
        advance(view, until: { self.phase(view) == "show" })
        waitForSearch { request != nil }
        XCTAssertNotNil(request)
        try XCTUnwrap(publish)(["status": "visibilityChanged"])
        view.updateNow()
        XCTAssertEqual(request?.isCancelled, true)
        XCTAssertEqual(view.runtime.value(of: "query"), "")
        XCTAssertEqual(view.runtime.value(of: "messages"), .list([]))
        XCTAssertNil(view.visualStyle(ofElement: "finder.placard"))
        XCTAssertNil(view.visualStyle(ofElement: "finder.note.0"))
    }

    private func search(_ query: String, in view: LoomMacPageView) throws {
        XCTAssertNotNil(view.pageRect(id: "finder.search"))
        view.runtime.set("query", .string(query))
        view.updateNow()
    }

    private func phase(_ view: LoomMacPageView) -> String {
        view.runtime.value(of: "phase")?.text ?? ""
    }

    private func advance(_ view: LoomMacPageView, until condition: () -> Bool, file: StaticString = #filePath, line: UInt = #line) {
        let start = Date().timeIntervalSince1970
        for i in 1...900 {
            if condition() { return }
            _ = view.display.advance(to: start + Double(i) / 120)
        }
        XCTAssertTrue(condition(), "Condition did not become true in 900 physics steps", file: file, line: line)
    }

    func testNativePlacardMeasuresTextAndFollowsTheBody() throws {
        let view = try makeGame()
        try search("found it!", in: view)
        advance(view, until: { self.phase(view) == "return" })
        let character = try XCTUnwrap(view.attachmentLayers(id: "finder").first)
        let placard = try XCTUnwrap(view.attachmentLayers(id: "finder.placard").first)
        let text = try XCTUnwrap(view.visualStyle(ofElement: "finder.message"))
        let time = try XCTUnwrap(view.visualStyle(ofElement: "finder.time"))
        let shortSize = placard.bounds.size
        XCTAssertEqual(text.text, "Found it!")
        XCTAssertEqual(time.text, "12:28")
        XCTAssertTrue(view.attachmentLayers(id: "finder.message").first?.isDescendant(of: placard) ?? false)
        XCTAssertNotNil(placard.mask)
        XCTAssertTrue(placard.isDescendant(of: character))
        func relative() throws -> CGPoint {
            let card = try view.unposed("finder.placard")
            let body = try view.unposed("finder")
            return CGPoint(x: card.minX - body.minX, y: card.minY - body.minY)
        }
        let offset = try relative()
        let start = placard.convert(CGPoint.zero, to: character)
        let before = character.transform.m41
        let flushes = view.runtime.stats.flushes
        let now = Date().timeIntervalSince1970
        for i in 1...8 { _ = view.display.advance(to: now + Double(i) / 120) }
        XCTAssertNotEqual(character.transform.m41, before)
        XCTAssertEqual(try relative(), offset)
        let moved = placard.convert(CGPoint.zero, to: character)
        let elapsed = 8 / 120.0
        let walk = LoomTimingCurve(.named("easeInOut")).value(at: elapsed / 0.16)
        XCTAssertEqual(moved.x, start.x)
        XCTAssertEqual(moved.y, start.y - 4 * walk, accuracy: 0.000001)
        XCTAssertEqual(view.runtime.stats.flushes, flushes)

        advance(view, until: { self.phase(view) == "show" })
        try search("piechart", in: view)
        advance(view, until: { view.runtime.value(of: "held")?.asInt == 1 })
        let longPlacard = try XCTUnwrap(view.attachmentLayers(id: "finder.placard").first)
        XCTAssertGreaterThan(longPlacard.bounds.width, shortSize.width)
        XCTAssertGreaterThan(longPlacard.bounds.height, shortSize.height)
    }

    func testHidingThePagePausesPhysicsAndSpriteAnimations() throws {
        let view = try makeGame()
        let previousSetting = LoomFrameClock.assumeVisible
        LoomFrameClock.assumeVisible = true
        defer { LoomFrameClock.assumeVisible = previousSetting }
        let window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        defer { window.close() }
        try search("kickoff", in: view)
        let floor = try XCTUnwrap(view.attachmentLayers(id: "finder.floor").first)
        func rate() -> Float { sequence(first: floor) { $0.superlayer }.reduce(1) { $0 * $1.speed } }
        XCTAssertTrue(view.showsMotion)
        XCTAssertEqual(rate(), 1)

        view.isHidden = true
        XCTAssertFalse(view.showsMotion)
        XCTAssertEqual(rate(), 0)
        let steps = try view.solver().steps
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.06))
        XCTAssertEqual(try view.solver().steps, steps)

        view.isHidden = false
        XCTAssertTrue(view.showsMotion)
        XCTAssertEqual(rate(), 1)
    }
}

private extension CALayer {
    func isDescendant(of ancestor: CALayer) -> Bool {
        var parent = superlayer
        while let current = parent {
            if current === ancestor { return true }
            parent = current.superlayer
        }
        return false
    }
}

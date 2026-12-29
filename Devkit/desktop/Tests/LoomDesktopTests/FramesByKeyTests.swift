#if os(Linux) || os(Windows)
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

private final class Frames: LoomFrameSource {
    var log: [String] = []
    var count = 1

    func open(_ key: String, reply: @escaping @Sendable (LoomFrameInfo?) -> Void) {
        log.append("open \(key)")
        if key.hasPrefix("late") { return }
        reply(key == "gone" ? nil : LoomFrameInfo(width: 20, height: 20, frames: count, rate: 30))
    }

    func frames(_ key: String, first: Int, count: Int, step: Int, width: Int, height: Int, reply: @escaping @Sendable (LoomFrameBytes?) -> Void) {
        log.append("\(first)+\(count) \(width)x\(height)")
        let row = width * 4 + 8
        reply(LoomFrameBytes(rowBytes: row, data: (0..<row * height * count).map { $0 % 4 == 2 || $0 % 4 == 3 ? 255 : 0 }))
    }

    func close(_ key: String) { log.append("close \(key)") }
}

final class FramesByKeyTests: DesktopStageTestCase {
    private static let size = CGSize(width: 40, height: 40)
    private let source = Frames()
    private var time = 0.0

    override func setUp() {
        super.setUp()
        hold(RustHostedPage.isOn, true) { RustHostedPage.isOn = $0 }
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        LoomFrames.source = source
    }

    override func tearDown() {
        LoomFrames.source = nil
        super.tearDown()
    }

    private func view(_ body: String) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile("state shown = true\nstate back = \"#000000\"\n" + body), frame: CGRect(origin: .zero, size: Self.size), trust: .app)
        view.backgroundToken = "clear"
        return view
    }

    private func draw(_ screen: Screen) {
        for _ in 0..<3 {
            time += 0.01
            screen.frame(Self.size, scale: 1, time: time)
            screen.sendMediaEvents()
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        }
    }

    private func pixels(_ screen: Screen) throws -> [UInt8] {
        let picture = try captureData(Self.size, 1, frame: { scale in
            self.time += 0.01
            screen.frame(Self.size, scale: scale, time: self.time)
        }) { step in
            screen.sendMediaEvents()
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
            return step < 4
        }
        return try capturedPixels(picture, byteCount: Int(Self.size.width * Self.size.height) * 4) { read in _ = try paintedData(CGSize(width: 10, height: 10)) { _ in read() } }
    }

    private func middle(_ pixels: [UInt8]) -> [UInt8] {
        let at = (20 * Int(Self.size.width) + 20) * 4
        return Array(pixels[at..<at + 4])
    }

    func testARustPageShowsThePictureOfAKeyFromItsSource() throws {
        let view = try view("ZStack { if shown { Media(\"frames:a:loop\").frame(width: 20, height: 20) } }.fillWidth().fillHeight().background(back)")
        let screen = try XCTUnwrap(view.surface as? Screen)
        draw(screen)
        XCTAssertTrue(screen.drawsRustPage, screen.fallbackReason ?? "")
        XCTAssertEqual(source.log.filter { !$0.contains("late") && !$0.contains("kept") }, ["open a", "0+1 20x20"])
        XCTAssertEqual(middle(try pixels(screen)), [0, 0, 255, 255])
        view.runtime.set("shown", .bool(false))
        draw(screen)
        XCTAssertEqual(middle(try pixels(screen)), [0, 0, 0, 255])
        XCTAssertFalse(source.log.contains("close a"))
        Thread.sleep(forTimeInterval: 2.1)
        view.runtime.set("back", .string("#010101"))
        _ = try pixels(screen)
        XCTAssertTrue(source.log.contains("close a"), "\(source.log)")
        XCTAssertEqual(source.log.filter { $0 == "open a" }.count, 1)
    }

    func testAnEffectNamedByFramesIsPaintedFromItsSourceAndOtherNamesStillGoToTheHost() throws {
        source.count = 4
        let view = LoomView(document: try LoomCompiler.compile("""
        import effects
        state done = 0
        on play() { effects.play("frames:fx:loop", "spot", ["size": 20, "duration": 0.5, "then": "finished"]) }
        on once() { effects.play("frames:fx:once", "spot", ["size": 20, "duration": 600, "then": "finished"]) }
        on gone() { effects.play("frames:gone:once", "spot", ["size": 20, "duration": 600, "then": "finished"]) }
        on fly() { effects.fly("frames:fx:loop", [0, 0, 20, 20], "spot", ["duration": 0.2, "then": "finished"]) }
        on host() { effects.play("effect:9", "spot", ["then": "finished"]) }
        on finished() { done += 1 }
        ZStack { Rect().fill("#000000").frame(width: 20, height: 20).id("spot") }.fillWidth().fillHeight().background("#000000")
        """, trust: .app), frame: CGRect(origin: .zero, size: Self.size), trust: .app)
        view.backgroundToken = "clear"
        var hostNames: [String] = []
        view.overlayEffects = { name, _ in
            hostNames.append(name)
            return nil
        }
        let screen = try XCTUnwrap(view.surface as? Screen)
        func done() -> Int { view.runtime.value(of: "done")?.asInt ?? -1 }
        func settle(_ count: Int) {
            let limit = Date(timeIntervalSinceNow: 3)
            while done() != count, Date() < limit { draw(screen) }
        }
        draw(screen)
        XCTAssertTrue(screen.drawsRustPage, screen.fallbackReason ?? "")
        XCTAssertEqual(middle(try pixels(screen)), [0, 0, 0, 255])

        XCTAssertTrue(view.runtime.handle("play", []))
        draw(screen)
        XCTAssertEqual(screen.overlayEffects.count, 1)
        XCTAssertEqual(source.log.first, "open fx")
        XCTAssertTrue(source.log.contains { $0.hasSuffix(" 20x20") }, "\(source.log)")
        XCTAssertEqual(middle(try pixels(screen)), [0, 0, 255, 255], "the page paints the frames itself")
        XCTAssertEqual(done(), 0)
        time += 1
        settle(1)
        XCTAssertEqual(done(), 1, "a loop ends by its duration")
        XCTAssertEqual(screen.overlayEffects.count, 0)
        XCTAssertEqual(middle(try pixels(screen)), [0, 0, 0, 255])

        XCTAssertTrue(view.runtime.handle("once", []))
        settle(2)
        XCTAssertEqual(done(), 2, "a played effect ends with its last frame")
        XCTAssertEqual(screen.overlayEffects.count, 0)

        XCTAssertTrue(view.runtime.handle("gone", []))
        settle(3)
        XCTAssertEqual(done(), 3, "an unknown key draws nothing and still finishes")
        XCTAssertEqual(screen.overlayEffects.count, 0)

        XCTAssertTrue(view.runtime.handle("fly", []))
        draw(screen)
        XCTAssertEqual(screen.overlayEffects.count, 1)
        time += 1
        settle(4)
        XCTAssertEqual(done(), 4)
        XCTAssertEqual(hostNames, [], "the host is not asked for a frames name")

        XCTAssertTrue(view.runtime.handle("host", []))
        settle(5)
        XCTAssertEqual(hostNames, ["effect:9"])
        XCTAssertEqual(done(), 5)
    }

    func testAPictureMovesInAWindowThatNeverBecomesKey() throws {
        source.count = 60
        func asked(_ key: String, takesKey: Bool) throws -> String? {
            let view = try view("Media(\"frames:\(key):loop\").frame(width: 20, height: 20)")
            let window = LoomPresentedWindow(size: Self.size)
            window._canBecomeKey = takesKey
            window.root.addSubview(view)
            source.log = []
            draw(try XCTUnwrap(view.surface as? Screen))
            return source.log.first { $0.contains("+") }
        }
        XCTAssertEqual(try asked("still", takesKey: true), "0+1 40x40")
        XCTAssertEqual(try asked("menu", takesKey: false), "0+4 40x40")
    }

    func testAPageHearsThatAKeyCannotBeOpened() throws {
        let view = try view("ZStack { Rectangle().fill(back).frame(width: 40, height: 40) Media(\"frames:gone:still\").frame(width: 20, height: 20).onChange { if newValue.event == \"failed\" { back = \"#ffffff\" } } }")
        let screen = try XCTUnwrap(view.surface as? Screen)
        draw(screen)
        XCTAssertEqual(middle(try pixels(screen)), [255, 255, 255, 255])
    }

    func testARowUsedAgainDoesNotShowThePictureOfTheOneBefore() throws {
        for keeps in [false, true] {
            let option = keeps ? ":keep" : ""
            let view = try view("state who = \"kept\"\nstate rows = [\"kept\"]\nVStack(spacing: 0) { Media(\"frames:\\(who):still\(option)\").frame(width: 40, height: 20) for item in rows key item { Media(\"frames:\\(item):still\(option)\").frame(width: 40, height: 20) } }")
            let screen = try XCTUnwrap(view.surface as? Screen)
            func halves() throws -> [UInt8] {
                draw(screen)
                let picture = try pixels(screen)
                return [picture[(10 * 40 + 20) * 4 + 2], picture[(30 * 40 + 20) * 4 + 2]]
            }
            draw(screen)
            view.runtime.set("who", .string("late"))
            view.runtime.set("rows", .list([.string("late")]))
            XCTAssertEqual(try halves(), [keeps ? 255 : 0, 0], option)
        }
    }

    func testAKeyWaitsForTheSource() throws {
        LoomFrames.source = nil
        let view = try view("Media(\"frames:late:loop\").frame(width: 20, height: 20)")
        let screen = try XCTUnwrap(view.surface as? Screen)
        draw(screen)
        LoomFrames.source = source
        draw(screen)
        XCTAssertTrue(source.log.contains("open late"), "\(source.log)")
    }

    func testFiveHundredEqualPicturesAreOneOpenAndOneBatch() throws {
        let view = try view("ZStack { for i in range(500) key i { Media(\"frames:b:loop\").frame(width: 20, height: 20) } }.fillWidth().fillHeight()")
        let screen = try XCTUnwrap(view.surface as? Screen)
        draw(screen)
        XCTAssertEqual(source.log.filter { !$0.hasPrefix("close") }, ["open b", "0+1 20x20"])
        XCTAssertEqual(middle(try pixels(screen)), [0, 0, 255, 255])
    }

    func testAPictureIsClippedAndScrolledAsARectInItsPlaceIs() throws {
        func take(_ child: String) throws -> [[UInt8]] {
            let view = try view("ScrollView { VStack(spacing: 0) { Spacer().frame(height: 10); \(child).frame(width: 20, height: 20); Spacer().frame(height: 60) } }.frame(width: 30, height: 24).background(\"#000000\")")
            let screen = try XCTUnwrap(view.surface as? Screen)
            draw(screen)
            var all = [try pixels(screen)]
            for distance in [-17.0, -40.0] {
                _ = screen.scroll(CGPoint(x: 20, y: 20), dx: 0, dy: distance, precise: true)
                draw(screen)
                all.append(try pixels(screen))
            }
            XCTAssertTrue(screen.drawsRustPage, screen.fallbackReason ?? "")
            return all
        }
        let picture = try take("Media(\"frames:c:loop\")"), rect = try take("Rect().fill(\"#ff0000\")")
        XCTAssertEqual(Set(rect).count, rect.count)
        for (step, (a, b)) in zip(picture, rect).enumerated() { XCTAssertTrue(a == b, "scroll \(step)") }
    }
}
#endif

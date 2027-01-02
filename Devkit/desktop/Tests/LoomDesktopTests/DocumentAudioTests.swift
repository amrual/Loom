@testable import LoomDesktop
@testable import LoomRenderer
import LoomAudio
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class DocumentAudioTests: ScreenTestCase {
    private final class Tone: LoomAudioAssetSource {
        let audioAssetScope = UUID().uuidString
        var audioAllowed = true
        private(set) var asked: [String] = []
        private let names: Set<String>
        private let data = Data([84, 71, 65, 49, 1, 0, 1, 0, 64, 31, 0, 0, 32, 3, 0, 0] + (0..<800).flatMap { _ in [0, 0, 0, 63] })

        init(_ names: Set<String> = ["tone"]) { self.names = names }

        func audioPayloadData(named name: String) -> Data? {
            asked.append(name)
            return names.contains(name) ? data : nil
        }
    }

    override var size: CGSize { CGSize(width: 200, height: 100) }
    private let engine = #"Rect().frame(width: 200, height: 100).sound("builtin:engine", loop: true)"#

    override func setUp() { LoomAudio.install() }

    override func tearDown() {
        LoomAudio.muted = false
        Desktop.screen = nil
    }

    private func countQuestions(_ work: () throws -> Void) rethrows -> Int {
        let answer = LoomStandardLibrary.scopedPluginQueries["audio.source"]
        var count = 0
        LoomStandardLibrary.scopedPluginQueries["audio.source"] = { args, view in
            count += 1
            return answer?(args, view) ?? .null
        }
        defer { LoomStandardLibrary.scopedPluginQueries["audio.source"] = answer }
        try work()
        return count
    }

    private func playManyFrames(_ stage: DesktopStage, _ view: LoomView) {
        for step in 1...120 { change("step", to: .int(step), stage, view) }
    }

    private func change(_ name: String, to value: Value, _ stage: DesktopStage, _ view: LoomView) {
        view.publish(name, value)
        view.updateNow()
        stage.draw(in: size)
    }

    private let restless = """
    state step = 0
    state name = "tone"
    Rect().frame(width: 200, height: 100 - step % 2).sound(name, loop: true)
    """

    private func show(_ body: String) throws -> Screen {
        let screen = try make(body)
        Desktop.screen = screen
        screen.clock.uptime = { 0 }
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    private func staged(_ body: String, sounds: LoomAudioAssetSource? = nil) throws -> (stage: DesktopStage, view: LoomView) {
        let before = LoomView.makeSurface, window = LoomViewWindow(size: size)
        addTeardownBlock { LoomView.makeSurface = before }
        DesktopStage.install()
        let stage = try DesktopStage(window, title: "Sound")
        Desktop.screen = stage.screen
        let view = LoomView(
            document: try LoomCompiler.compile(body),
            context: LoomUIContext(theme: .light, localize: { $0 }),
            frame: window.root.bounds,
            trust: .app
        )
        view.sounds = sounds
        window.root.addSubview(view)
        for _ in 0..<3 { stage.draw(in: size) }
        return (stage, view)
    }

    private func isSilent(after seconds: Double = 0.1) -> Bool {
        _ = loudest(within: seconds)
        return loudest(within: 0.1) == 0
    }

    func testATapPlaysASound() throws {
        let screen = try show("""
        import audio
        Rect().frame(width: 200, height: 100).onTap { audio.play("builtin:blip") }
        """)
        XCTAssertEqual(loudest(within: 0.1), 0)
        _ = try pictureData(screen, steps: [.click(50, 50)])
        screen.frame(size, scale: 1, time: 0.1)
        XCTAssertGreaterThan(loudest(within: 0.3), 0.1)
    }

    func testASoundStopsWhenItsPageIsClosed() throws {
        var screen: Screen? = try show(engine)
        XCTAssertGreaterThan(loudest(within: 0.2), 0.01)
        weak var closed = screen
        Desktop.screen = nil
        screen = nil
        XCTAssertNil(closed)
        XCTAssertTrue(isSilent())
    }

    func testASoundStopsWhenItsPageIsReplaced() throws {
        let (stage, view) = try staged(engine)
        XCTAssertGreaterThan(loudest(within: 0.2), 0.01)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Text(\"Quiet\")"))
        stage.draw(in: size)
        XCTAssertTrue(isSilent())
    }

    func testAProgramGivesASoundAndTakesItBack() throws {
        let tone = try Tone()
        let (stage, view) = try staged("""
        state step = 0
        Rect().frame(width: 200, height: 100 - step).sound("tone", loop: true)
        """, sounds: tone)
        XCTAssertGreaterThan(loudest(within: 0.4), 0.1)
        tone.audioAllowed = false
        XCTAssertTrue(isSilent(after: 0.4))
        tone.audioAllowed = true
        view.publish("step", .int(1))
        view.updateNow()
        XCTAssertGreaterThan(loudest(within: 0.4), 0.1)
        withExtendedLifetime(stage) {}
    }

    func testAPageAsksNothingUntilItsSourceIsSet() throws {
        let (stage, view) = try staged(restless)
        XCTAssertEqual(countQuestions { playManyFrames(stage, view) }, 0)
        XCTAssertTrue(isSilent())
        let tone = try Tone()
        view.sounds = tone
        change("step", to: .int(1), stage, view)
        XCTAssertGreaterThan(loudest(within: 0.4), 0.1)
        XCTAssertEqual(tone.asked, ["tone"])
        XCTAssertEqual(countQuestions { playManyFrames(stage, view) }, 0)
        XCTAssertEqual(tone.asked, ["tone"])
    }

    func testAPageThatOnlyMovesHearsASourceThatIsSetLate() throws {
        let (stage, view) = try staged("""
        Physics(gravity: [0, 0], bounds: false) {
            Circle().frame(width: 20, height: 20).offset(x: 10, y: 40).body(.dynamic, velocity: [20, 0]).sound("tone", loop: true)
        }.frame(width: 200, height: 100)
        """)
        let tone = try Tone()
        XCTAssertEqual(countQuestions { stageFrames(size, 120, step: 1 / 60) }, 0)
        view.sounds = tone
        stageFrames(size, 2, step: 1 / 60)
        XCTAssertGreaterThan(loudest(within: 0.4), 0.1)
        XCTAssertEqual(tone.asked, ["tone"])
        withExtendedLifetime(stage) {}
    }

    func testASourceIsAskedOnceForAMissingSoundUntilItOrTheNameChanges() throws {
        let first = try Tone(["other"]), second = try Tone()
        let (stage, view) = try staged(restless, sounds: first)
        XCTAssertEqual(first.asked, ["tone"])
        XCTAssertEqual(countQuestions { playManyFrames(stage, view) }, 0)
        XCTAssertTrue(isSilent())
        change("name", to: .string("other"), stage, view)
        XCTAssertGreaterThan(loudest(within: 0.4), 0.1)
        change("name", to: .string("tone"), stage, view)
        XCTAssertTrue(isSilent(after: 0.4))
        XCTAssertEqual(first.asked, ["tone", "other"])
        view.sounds = second
        change("step", to: .int(1), stage, view)
        XCTAssertGreaterThan(loudest(within: 0.4), 0.1)
        XCTAssertEqual(second.asked, ["tone"])
        XCTAssertEqual(countQuestions { playManyFrames(stage, view) }, 0)
        XCTAssertEqual((first.asked + second.asked), ["tone", "other", "tone"])
    }

    func testAViewAsWideAsASoundIsLongAsksOnce() throws {
        for (name, width) in [("other", 20.0), ("tone", 30.0)] {
            let tone = try Tone([name])
            var opened: (stage: DesktopStage, view: LoomView)?
            XCTAssertEqual(try countQuestions {
                let page = try staged("""
                import audio
                state step = 0
                VStack { Rect().frame(width: 20 + step % 2 + (audio.duration("tone") ?? 0) * 100, height: 20).id("bar") }
                """, sounds: tone)
                playManyFrames(page.stage, page.view)
                opened = page
            }, 3, name)
            let (stage, view) = try XCTUnwrap(opened)
            XCTAssertEqual(countQuestions { playManyFrames(stage, view) }, 0, name)
            XCTAssertEqual(tone.asked, ["tone"], name)
            XCTAssertEqual(Double(view.rect(of: try XCTUnwrap(view.element(id: "bar"))).width), width, accuracy: 0.001)
        }
    }

    func testAMutedHostIsSilentWithAndWithoutASourceOfItsOwn() throws {
        for (name, sounds) in [("builtin:engine", nil), ("tone", try Tone())] {
            let (stage, view) = try staged("""
            state step = 0
            Rect().frame(width: 200, height: 100 - step % 2).sound("\(name)", loop: true)
            """, sounds: sounds)
            XCTAssertGreaterThan(loudest(within: 0.4), 0.01, name)
            LoomAudio.muted = true
            XCTAssertTrue(isSilent(after: 0.5), name)
            XCTAssertEqual(countQuestions { playManyFrames(stage, view) }, 1, name)
            XCTAssertEqual(countQuestions { playManyFrames(stage, view) }, 0, name)
            XCTAssertTrue(isSilent(), name)
            LoomAudio.muted = false
            change("step", to: .int(1), stage, view)
            XCTAssertGreaterThan(loudest(within: 0.4), 0.01, name)
        }
    }

    func testAnotherScreenPausesTheSound() throws {
        let screen = try show(engine)
        XCTAssertGreaterThan(loudest(within: 0.2), 0.01)
        Desktop.screen = nil
        XCTAssertTrue(isSilent(after: 0.4))
        Desktop.screen = screen
        XCTAssertGreaterThan(loudest(within: 0.4), 0.01)
    }

    func testAnEmbeddedDocumentIsSilentWhileItIsNotShown() throws {
        let child = try make("Rect().frame(width: 50, height: 50).sound(\"builtin:hum\", loop: true)")
        let screen = try show("""
        state open = false
        VStack { if open { Media("screen:child").frame(width: 50, height: 50) } }
        """)
        screen.embedded = { $0 == "screen:child" ? child : nil }
        for (frame, open) in [true, false, true].enumerated() {
            screen.change(0) { $0.set("open", .bool(open)) }
            screen.frame(size, scale: 1, time: Double(frame + 1))
            XCTAssertEqual(isSilent(after: 0.4), !open, "\(frame)")
        }
    }

    func testAScrolledViewIsPlacedWhereItIsSeen() throws {
        let screen = try show("""
        ScrollView { VStack(spacing: 0) { Rect().frame(width: 200, height: 300); Rect().frame(width: 50, height: 50).id("horn") } }.frame(width: 200, height: 100)
        """)
        let horn = try XCTUnwrap(screen.element(withId: "horn"))
        let before = screen.absoluteFrame(horn)
        screen.runtime.root.forEachDescendant { if $0.kind == .scroll { $0.scrollOffset.y = 250 } }
        if screen.runtime.root.kind == .scroll { screen.runtime.root.scrollOffset.y = 250 }
        XCTAssertEqual(before.minY, 300)
        XCTAssertEqual(screen.absoluteFrame(horn).minY, 50)
    }
}

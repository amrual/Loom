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
        private let name: String
        private let data = Data([84, 71, 65, 49, 1, 0, 1, 0, 64, 31, 0, 0, 32, 3, 0, 0] + (0..<800).flatMap { _ in [0, 0, 0, 63] })

        init(_ name: String = "tone") { self.name = name }

        func audioPayloadData(named name: String) -> Data? {
            asked.append(name)
            return name == self.name ? data : nil
        }
    }

    override var size: CGSize { CGSize(width: 200, height: 100) }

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

    private func show(_ body: String) throws -> Screen {
        let screen = try make(body)
        Desktop.screen = screen
        screen.clock.uptime = { 0 }
        draw(screen, at: 0)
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

    func testAProgramSilencesASoundGivesItBackAndEndsItWithItsDocument() throws {
        let tone = Tone()
        let (stage, view) = try staged("""
        state step = 0
        Rect().frame(width: 200, height: 100 - step).sound("tone", loop: true)
        """, sounds: tone)
        XCTAssertGreaterThan(loudest(within: 0.4), 0.1)
        let switches: [(Bool) -> Void] = [{ tone.audioAllowed = !$0 }, { LoomAudio.muted = $0 }]
        for (step, silence) in switches.enumerated() {
            silence(true)
            XCTAssertTrue(isSilent(after: 0.5), "\(step)")
            silence(false)
            view.publish("step", .int(step + 1))
            view.updateNow()
            XCTAssertGreaterThan(loudest(within: 0.4), 0.1, "\(step)")
        }
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Text(\"Quiet\")"))
        stage.draw(in: size)
        XCTAssertTrue(isSilent())
    }

    func testAPageThatOnlyMovesHearsASourceThatIsSetLateAndTheNextOne() throws {
        let (stage, view) = try staged("""
        Physics(gravity: [0, 0], bounds: false) {
            Circle().frame(width: 20, height: 20).offset(x: 10, y: 40).body(.dynamic, velocity: [20, 0]).sound("tone", loop: true)
        }.frame(width: 200, height: 100)
        """)
        for (tone, isHeard) in [(Tone("other"), false), (Tone(), true)] {
            XCTAssertEqual(countQuestions { stageFrames(size, 120, step: 1 / 60) }, 0)
            view.sounds = tone
            stageFrames(size, 2, step: 1 / 60)
            XCTAssertEqual(loudest(within: 0.4) > 0.1, isHeard)
            XCTAssertEqual(tone.asked, ["tone"])
        }
        withExtendedLifetime(stage) {}
    }

    func testAnotherScreenPausesTheSoundAndAClosedOneStopsIt() throws {
        var screen: Screen? = try show("Rect().frame(width: 200, height: 100).sound(\"builtin:engine\", loop: true)")
        XCTAssertGreaterThan(loudest(within: 0.2), 0.01)
        Desktop.screen = nil
        XCTAssertTrue(isSilent(after: 0.4))
        Desktop.screen = screen
        XCTAssertGreaterThan(loudest(within: 0.4), 0.01)
        weak var closed = screen
        Desktop.screen = nil
        screen = nil
        XCTAssertNil(closed)
        XCTAssertTrue(isSilent())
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
            draw(screen, at: Double(frame + 1))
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

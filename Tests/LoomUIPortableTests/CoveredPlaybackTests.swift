#if LOOM_PORTABLE
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class CoveredPlaybackTests: HeldMotionTestCase {
    private final class Player: LoomLayerProvider, LoomHostedPlaybackLayer {
        let nativeContent: LoomHostLayer = SimpleLayer()
        let playsMedia = true, playsInBackgroundWindow: Bool, playbackVisibleAncestorID: String?
        var onPlaybackEvent: ((Value) -> Void)?
        var isPlaying = false

        init(background: Bool = false, ancestor: String? = nil) { (playsInBackgroundWindow, playbackVisibleAncestorID) = (background, ancestor) }
        func update(_ element: LoomMediaSlot, size: CGSize, scale: CGFloat, space: LoomColorSpace, theme: LoomTheme) {}
        func setPlayable(_ playable: Bool) { isPlaying = playable }
    }

    private let window = LoomViewWindow(size: CGSize(width: 400, height: 300))

    override func tearDown() {
        TestSheet.closeAll()
        super.tearDown()
    }

    private func players(in parent: LoomHostView) throws -> [String: Player] {
        let players = ["clip": Player(), "row": Player(ancestor: "tile"), "call": Player(background: true)]
        let view = LoomView(document: try LoomCompiler.compile("HStack { for name in [\"clip\", \"row\", \"call\"] { Media(name).frame(width: 20, height: 20) } }.id(\"tile\")"),
                            frame: parent.bounds, layers: { players[$0.image] }, trust: .app)
        parent.addSubview(view)
        view.updateNow()
        return players
    }

    private func modal(_ fill: String, animated: Bool = false) throws -> TestSheet {
        let chrome = """
        state modal = nil
        state requested = nil
        state bw = 0
        state bh = 0
        state moves = nil
        state shown = true
        on present(steps, layer) { moves = ["n": 1, "done": "chrome", "chrome": ["duration": 0.2, "opacity": [0, 1]]] }
        on dismiss(kind, layer) { moves = ["n": 2, "done": "chrome", "chrome": ["duration": 0.2, "opacity": [1, 0]]] }
        ZStack {
            if requested != nil { Rect()\(fill).opacity(shown ? 1 : 0).fillWidth().fillHeight() }
            Media("modal:content").frame(width: requested[0], height: requested[1]).id("modal.content")
            Rect().frame(width: 1, height: 1).keyframes(opacity: moves == nil ? [] : moves.chrome.opacity, duration: 0.2, restart: moves == nil ? 0 : moves.n).id("modal.motion.chrome")
        }.frame(width: bw, height: bh)
        """
        let sheet = TestSheet(try LoomCompiler.compile(chrome), ["animated": .bool(animated)])
        sheet.open(in: window)
        return sheet
    }

    private func playing(_ players: [String: Player]) -> Set<String> { Set(players.filter(\.value.isPlaying).keys) }

    func testAClipRestsUnderAWindowThatHidesItAndGoesOnWhenThatOneBeginsToClose() throws {
        let under = try players(in: window.root), all: Set = ["clip", "row", "call"]
        XCTAssertEqual(playing(under), all)
        for open in [".background(\"#10101080\")", ".background(\"#101010\").cornerRadius(20)", ""] {
            let sheet = try modal(open)
            XCTAssertEqual(playing(under), all, open)
            sheet.close()
        }
        let cover = try modal(".backdrop(material: \"ultraDark\")", animated: true)
        XCTAssertEqual(playing(under), all, "what is under it still shows while it comes in")
        pass(1)
        XCTAssertEqual(playing(under), ["call"])
        let inside = try players(in: cover.content), above = try players(in: { $0.frame = window.root.bounds; window.root.addSubview($0); return $0 }(LoomHostView(frame: .zero)))
        XCTAssertEqual([playing(inside), playing(above)], [all, all])
        cover.set(["shown": false])
        XCTAssertEqual(playing(under), all)
        cover.set(["shown": true])
        XCTAssertEqual(playing(under), ["call"])
        cover.close()
        XCTAssertEqual(playing(under), all)
        XCTAssertTrue(cover.content.window != nil, "the window is still on its way out")
    }
}
#endif

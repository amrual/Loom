import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class MockLottieMedia: LoomMediaPlaybackControl {
    let view = NSView()
    var onPlaybackEvent: ((Value) -> Void)?
    var source: LoomMediaSource?
    var revisions: [Int] = []
    var payloadText: String?

    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {
        let parsed = LoomMediaSource(element.image)
        source = parsed
        guard let payload = parsed?.payload else { return }
        if revisions.last != payload.revision { revisions.append(payload.revision) }
        payloadText = String(data: payload.data, encoding: .utf8)
    }
}

private final class MockLottieLayer: LoomHostedPlaybackLayer {
    let layer = CALayer()
    var onPlaybackEvent: ((Value) -> Void)?
    var source: LoomMediaSource?
    var revisions: [Int] = []

    func update(_ element: LoomMediaSlot, size: CGSize, scale: CGFloat, space: CGColorSpace, theme: LoomTheme) {
        let parsed = LoomMediaSource(element.image)
        source = parsed
        guard let payload = parsed?.payload else { return }
        if revisions.last != payload.revision { revisions.append(payload.revision) }
    }
}

final class MediaDataTests: XCTestCase {
    private let id = "mock.welcome"
    private var made: [MockLottieMedia] = []

    override func tearDown() {
        LoomMediaData.remove(id: id)
        made = []
        super.tearDown()
    }

    private func mockJSON(_ frames: Int) -> Data {
        Data("{\"v\":\"5.7.4\",\"fr\":60,\"ip\":0,\"op\":\(frames),\"w\":64,\"h\":64,\"layers\":[]}".utf8)
    }

    private func view(_ source: String) throws -> LoomMacPageView {
        let view = try openPage(source, width: 200, height: 100)
        view.media = { [unowned self] e, _ in
            guard LoomMediaSource(e.image)?.kind == "lottie" else { return nil }
            let m = MockLottieMedia()
            self.made.append(m)
            return m
        }
        view.updateNow()
        return view
    }

    func testSourcesParseNamesDataIdsAndPlaybackFlags() throws {
        let named = try XCTUnwrap(LoomMediaSource("lottie:duck:once:tint"))
        XCTAssertEqual(named.kind, "lottie")
        XCTAssertEqual(named.name, "duck")
        XCTAssertFalse(named.isData)
        XCTAssertNil(named.dataID)
        XCTAssertTrue(named.once)
        XCTAssertEqual(named.flags, ["once", "tint"])

        let data = try XCTUnwrap(LoomMediaSource("lottie:data:abc:loop:paused:manual:from=12:to=48:play=3"))
        XCTAssertTrue(data.isData)
        XCTAssertEqual(data.dataID, "abc")
        XCTAssertTrue(data.loop)
        XCTAssertFalse(data.playing)
        XCTAssertFalse(data.autoplay)
        XCTAssertEqual(data.from, 12)
        XCTAssertEqual(data.to, 48)
        XCTAssertEqual(data.replay, "3")
        XCTAssertTrue(LoomMediaSource("lottie:data:abc")?.playing == true)
        XCTAssertTrue(LoomMediaSource("lottie:data:abc")?.autoplay == true)
        XCTAssertNil(LoomMediaSource("lottie"))
        XCTAssertNil(LoomMediaSource("lottie:data:"))
    }

    func testRegisteredBytesReachTheHostControlAndReloadInPlace() throws {
        let source = LoomMediaData.register(mockJSON(60), id: id)
        XCTAssertEqual(source, "lottie:data:\(id)")
        XCTAssertNil(LoomMediaSource("sticker:data:\(id)")?.payload)
        let view = try view("ZStack { Media(\"\(source):loop:from=0:to=30\").frame(width: 64, height: 64) }")
        let control = try XCTUnwrap(made.first)
        XCTAssertEqual(made.count, 1)
        XCTAssertEqual(control.source?.to, 30)
        XCTAssertTrue(control.source?.loop == true)
        XCTAssertTrue(control.payloadText?.contains("\"op\":60") == true)
        XCTAssertEqual(control.revisions.count, 1)

        LoomMediaData.register(mockJSON(90), id: id)
        XCTAssertEqual(made.count, 1)
        XCTAssertEqual(control.revisions.count, 2)
        XCTAssertTrue(control.payloadText?.contains("\"op\":90") == true)
        _ = view
    }

    func testPlaybackFlagsFollowStateWithoutRecreatingTheControl() throws {
        let source = LoomMediaData.register(mockJSON(60), id: id)
        let view = try view("""
        state paused = false
        state taps = 0
        ZStack { Media(paused ? "\(source):paused:play=\\(taps)" : "\(source):play=\\(taps)").frame(width: 64, height: 64) }
        """)
        let control = try XCTUnwrap(made.first)
        XCTAssertTrue(control.source?.playing == true)
        XCTAssertEqual(control.source?.replay, "0")
        view.runtime.set("paused", .bool(true))
        view.runtime.set("taps", .int(1))
        view.updateNow()
        XCTAssertEqual(made.count, 1)
        XCTAssertTrue(control.source?.playing == false)
        XCTAssertEqual(control.source?.replay, "1")
    }

    func testTheEndEventRunsOnChangeAndNeverTapsTheParent() throws {
        let source = LoomMediaData.register(mockJSON(60), id: id)
        let view = try view("""
        state ended = 0
        state frame = -1
        state taps = 0
        ZStack {
            Media("\(source):once").frame(width: 64, height: 64).onChange { if newValue.event == "end" { ended += 1; frame = newValue.frame } }
            Media("\(source):once:still").frame(width: 32, height: 32)
        }.onTap { taps += 1 }
        """)
        XCTAssertEqual(made.count, 2)
        let withHandler = try XCTUnwrap(made.first { $0.source?.still == false })
        let withoutHandler = try XCTUnwrap(made.first { $0.source?.still == true })
        withHandler.onPlaybackEvent?(LoomMediaPlaybackEvent.ended(frame: 59))
        withoutHandler.onPlaybackEvent?(LoomMediaPlaybackEvent.ended(frame: 59))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "ended"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "frame"), .int(59))
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(0))
    }

    func testFrameTriggersParse() throws {
        let source = try XCTUnwrap(LoomMediaSource("lottie:data:abc:at=30,10:at=90:at=-2:at=x"))
        XCTAssertEqual(source.frameTriggers, [10, 30, 90])
        XCTAssertEqual(LoomMediaSource("lottie:duck")?.frameTriggers, [])
        XCTAssertEqual(LoomMediaPlaybackEvent.reached(frame: 30), .record(["event": .string("frame"), "frame": .int(30)]))
        XCTAssertEqual(LoomMediaPlaybackEvent.loaded(frames: 60), .record(["event": .string("load"), "frames": .int(60)]))
    }

    func testHostedLayersReloadRegisteredBytesAndSendPlaybackEventsInAView() throws {
        let source = LoomMediaData.register(mockJSON(60), id: id)
        var layers: [MockLottieLayer] = []
        let view = openPage(document: try LoomCompiler.compile("""
        state frames = 0
        state hits = []
        state taps = 0
        ZStack {
            Media("\(source):at=15,45").frame(width: 64, height: 64).onChange {
                if newValue.event == "load" { frames = newValue.frames }
                if newValue.event == "frame" { hits = hits + [newValue.frame] }
            }
        }.onTap { taps += 1 }
        """), frame: NSRect(x: 0, y: 0, width: 200, height: 100), layers: { e in
            guard LoomMediaSource(e.image)?.kind == "lottie" else { return nil }
            let layer = MockLottieLayer()
            layers.append(layer)
            return layer
        })
        view.updateNow()
        let layer = try XCTUnwrap(layers.first)
        XCTAssertEqual(layer.source?.frameTriggers, [15, 45])
        XCTAssertEqual(layer.revisions.count, 1)
        LoomMediaData.register(mockJSON(90), id: id)
        XCTAssertEqual(layers.count, 1)
        XCTAssertEqual(layer.revisions.count, 2)
        LoomMediaData.register(mockJSON(30), id: "mock.other")
        LoomMediaData.remove(id: "mock.other")
        XCTAssertEqual(layer.revisions.count, 2)

        layer.onPlaybackEvent?(LoomMediaPlaybackEvent.loaded(frames: 90))
        layer.onPlaybackEvent?(LoomMediaPlaybackEvent.reached(frame: 15))
        layer.onPlaybackEvent?(LoomMediaPlaybackEvent.reached(frame: 45))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "frames"), .int(90))
        XCTAssertEqual(view.runtime.value(of: "hits"), .list([.int(15), .int(45)]))
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(0))
    }

    func testHostedLayersInALayerHostReloadAndRunOnChange() throws {
        let source = LoomMediaData.register(mockJSON(60), id: id)
        var layers: [MockLottieLayer] = []
        let host = LoomLayerHost(document: try LoomCompiler.compile("""
        state ended = -1
        HStack(spacing: 0) {
            Media("\(source):once").frame(width: 16, height: 16).onChange { if newValue.event == "end" { ended = newValue.frame } }
        }
        """), size: CGSize(width: 16, height: 16), layers: { _ in
            let layer = MockLottieLayer()
            layers.append(layer)
            return layer
        })
        let layer = try XCTUnwrap(layers.first)
        XCTAssertEqual(layer.revisions.count, 1)
        LoomMediaData.register(mockJSON(90), id: id)
        XCTAssertEqual(layer.revisions.count, 2)
        layer.onPlaybackEvent?(LoomMediaPlaybackEvent.ended(frame: 89))
        host.updateNow()
        XCTAssertEqual(host.value(of: "ended"), .int(89))
    }

    func testHostedPlaybackLayersFollowFlagChangesWithoutBeingRecreated() throws {
        let source = LoomMediaData.register(mockJSON(60), id: id)
        var layers: [MockLottieLayer] = []
        let host = LoomLayerHost(document: try LoomCompiler.compile("""
        state paused = false
        state taps = 0
        state other = false
        HStack(spacing: 0) {
            Media(other ? "lottie:data:mock.other" : paused ? "\(source):paused:play=\\(taps)" : "\(source):play=\\(taps)").frame(width: 16, height: 16)
        }
        """), size: CGSize(width: 16, height: 16), layers: { _ in
            let layer = MockLottieLayer()
            layers.append(layer)
            return layer
        })
        let layer = try XCTUnwrap(layers.first)
        XCTAssertTrue(layer.source?.playing == true)
        host.set("paused", .bool(true))
        host.set("taps", .int(1))
        host.updateNow()
        XCTAssertEqual(layers.count, 1)
        XCTAssertTrue(layer.source?.playing == false)
        XCTAssertEqual(layer.source?.replay, "1")
        LoomMediaData.register(mockJSON(90), id: id)
        XCTAssertEqual(layer.revisions.count, 2)
        host.set("other", .bool(true))
        host.updateNow()
        XCTAssertEqual(layers.count, 2)
        XCTAssertEqual(layers.last?.source?.dataID, "mock.other")
        LoomMediaData.register(mockJSON(30), id: id)
        XCTAssertEqual(layer.revisions.count, 2)
        XCTAssertEqual(LoomMediaSource("lottie:data:a:loop")?.identity, LoomMediaSource("lottie:data:a:paused:play=2")?.identity)
        XCTAssertNotEqual(LoomMediaSource("lottie:data:a")?.identity, LoomMediaSource("lottie:a")?.identity)
    }
}

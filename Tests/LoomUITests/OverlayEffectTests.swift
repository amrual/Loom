import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class TestOverlayEffect: LoomOverlayEffect {
    let layer = CALayer()
    var finish: (() -> Void)?
    var played = 0
    func play(finished: @escaping () -> Void) {
        played += 1
        finish = finished
    }
}

private final class EffectFrames: LoomFrameSource {
    var opened: [String] = [], asked = 0

    func open(_ key: String, reply: @escaping @Sendable (LoomFrameInfo?) -> Void) {
        opened.append(key)
        reply(key == "gone" ? nil : LoomFrameInfo(width: 8, height: 8, frames: 4, rate: 30))
    }

    func frames(_ key: String, first: Int, count: Int, step: Int, width: Int, height: Int, reply: @escaping @Sendable (LoomFrameBytes?) -> Void) {
        asked += 1
        reply(LoomFrameBytes(rowBytes: width * 4, data: [UInt8](repeating: 255, count: width * height * 4 * count)))
    }

    func close(_ key: String) {}
}

final class OverlayEffectTests: XCTestCase {
    private func pictures(under layer: CALayer?) -> Int {
        guard let layer else { return 0 }
        return (layer.contents == nil ? 0 : 1) + (layer.sublayers ?? []).reduce(0) { $0 + pictures(under: $1) }
    }

    private func drain() {
        for _ in 0..<3 { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
    }

    private func telegramKeyframes(from source: CGPoint, to target: CGPoint, elevation: CGFloat) -> [CGPoint] {
        let mid = CGPoint(x: (source.x + target.x) / 2, y: source.y - elevation)
        let x1 = source.x, y1 = source.y, x2 = mid.x, y2 = mid.y, x3 = target.x, y3 = target.y
        let d = (x1 - x2) * (x1 - x3) * (x2 - x3)
        let a = (x3 * (y2 - y1) + x2 * (y1 - y3) + x1 * (y3 - y2)) / d
        let b = (x1 * x1 * (y2 - y3) + x3 * x3 * (y1 - y2) + x2 * x2 * (y3 - y1)) / d
        let c = (x2 * x2 * (x3 * y1 - x1 * y3) + x2 * (x1 * x1 * y3 - x3 * x3 * y1) + x1 * x3 * (x3 - x1) * y2) / d
        return (0..<10).map { i in
            let k = CGFloat(i) / 9
            let x = source.x * (1 - k) + target.x * k
            return CGPoint(x: x, y: a * x * x + b * x + c)
        }
    }

    func testParabolaMatchesTheReactionFlightInUnflippedSpace() {
        let height: CGFloat = 400
        for (from, to) in [(CGPoint(x: 20, y: 300), CGPoint(x: 200, y: 60)), (CGPoint(x: 250, y: 40), CGPoint(x: 30, y: 350))] {
            let up = { (p: CGPoint) in CGPoint(x: p.x, y: height - p.y) }
            let reference = telegramKeyframes(from: up(from), to: up(to), elevation: up(from).y < up(to).y ? 50 : -50).map(up)
            let ours = LoomParabola.points(from: from, to: to, elevation: 50)
            for (r, o) in zip(reference, ours) {
                XCTAssertEqual(r.x, o.x, accuracy: 0.001)
                XCTAssertEqual(r.y, o.y, accuracy: 0.01)
            }
        }
        let vertical = LoomParabola.points(from: CGPoint(x: 10, y: 100), to: CGPoint(x: 10, y: 10), elevation: 50)
        XCTAssertTrue(vertical.allSatisfy { $0.x.isFinite && $0.y.isFinite }, "a vertical flight has no division by zero")
    }

    func testVerticalFlightInstallsFiniteKeyframesAndPulse() throws {
        let layer = CALayer()
        let start = CGPoint(x: 35, y: 140), end = CGPoint(x: 35, y: 20)
        LoomParabola.animate(layer, from: start, to: end, duration: 0.4)
        let move = try XCTUnwrap(layer.animation(forKey: "position") as? CAKeyframeAnimation)
        let points = try XCTUnwrap(move.values as? [NSValue]).map(\.pointValue)
        XCTAssertEqual(points, LoomParabola.points(from: start, to: end, elevation: 50))
        let pulse = try XCTUnwrap(layer.animation(forKey: "transform.scale") as? CABasicAnimation)
        XCTAssertEqual(pulse.duration, move.duration / 2)
        XCTAssertTrue(pulse.autoreverses)
    }

    func testEffectLayersSuppressImplicitAnimations() {
        let shape = LoomEffects.shapeLayer(scale: 2)
        let gradient = LoomEffects.gradientLayer(scale: 1)
        let video = LoomEffects.videoLayer()
        XCTAssertEqual(shape.contentsScale, 2)
        XCTAssertEqual(gradient.contentsScale, 1)
        for layer: CALayer in [shape, gradient, video] {
            for key in ["bounds", "opacity", "path", "colors"] {
                let action = layer.action(forKey: key)
                XCTAssertTrue(action == nil || action is NSNull)
            }
        }
    }

    func testEffectsLibraryCompiles() throws {
        XCTAssertNoThrow(try LoomCompiler.compile("""
        import effects
        state origin = [0, 0, 10, 10]
        on go() {
            effects.fly("sticker:1", origin, "status", ["then": "landed", "duration": 0.2])
            effects.play("effect:1", "status", ["size": 80, "anchor": "trailing", "inset": 14])
        }
        on landed() {}
        Text("x").id("status")
        """, trust: .user))
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testAFramesNameIsDrawnByTheEngineAndOtherNamesStillGoToTheHost() throws {
        let source = EffectFrames()
        LoomFrames.source = source
        defer { LoomFrames.source = nil }
        let document = try LoomCompiler.compile("""
        import effects
        state done = 0
        on play() { effects.play("frames:a:once", "row", ["size": 80, "then": "finished"]) }
        on host() { effects.play("effect:9", "row", ["then": "finished"]) }
        on gone() { effects.play("frames:gone:once", "row", ["duration": 0.1, "then": "finished"]) }
        on fly() { effects.fly("frames:a:loop", [0, 0, 20, 20], "row", ["then": "finished"]) }
        on finished() { done += 1 }
        ZStack(alignment: .topLeading) {
            Rect().fill("blue").frame(width: 200, height: 30).offset(x: 10, y: 100).id("row")
        }.frame(width: 300, height: 300)
        """, trust: .app)
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: .app, rendersInitially: false)
        var hostNames: [String] = []
        view.overlayEffects = { name, _ in
            hostNames.append(name)
            return nil
        }
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        func wait(until done: () -> Bool) {
            let limit = Date().addingTimeInterval(3)
            while !done(), Date() < limit {
                RunLoop.main.run(until: Date().addingTimeInterval(0.01))
                clock.advance()
            }
        }
        func done() -> Int { view.runtime.value(of: "done")?.asInt ?? -1 }
        let before = pictures(under: view.layer)

        view.runtime.handle("play", [])
        XCTAssertEqual(view.overlayEffectCount, 1)
        XCTAssertEqual(LoomFramesEffect.count, 1)
        wait { pictures(under: view.layer) > before }
        XCTAssertEqual(source.opened, ["a"])
        XCTAssertGreaterThan(pictures(under: view.layer), before, "the engine shows the frames itself")
        wait { done() == 1 }
        XCTAssertEqual(done(), 1, "the effect ends with its last frame")
        wait { view.overlayEffectCount == 0 }
        XCTAssertEqual(view.overlayEffectCount, 0)
        XCTAssertEqual(LoomFramesEffect.count, 0, "the registration is freed")
        XCTAssertEqual(hostNames, [], "the host is not asked for a frames name")

        view.runtime.handle("host", [])
        XCTAssertEqual(hostNames, ["effect:9"])
        wait { done() == 2 }
        XCTAssertEqual(done(), 2)

        view.runtime.handle("gone", [])
        XCTAssertEqual(view.overlayEffectCount, 1)
        wait { done() == 3 }
        XCTAssertEqual(done(), 3, "an unknown key draws nothing and still finishes")
        XCTAssertEqual(pictures(under: view.layer), before)
        XCTAssertEqual(LoomFramesEffect.count, 0)

        view.runtime.handle("fly", [])
        XCTAssertEqual(view.overlayEffectCount, 1)
        wait { done() == 4 }
        XCTAssertEqual(done(), 4)
        XCTAssertEqual(view.overlayEffectCount, 0)
        XCTAssertEqual(LoomFramesEffect.count, 0)
        XCTAssertEqual(hostNames, ["effect:9"])
    }

    @MainActor func testFlightFollowsTheParabolaAndCallsThenOnLanding() throws {
        LoomStandardLibrary.reduceMotionOverride = false
        defer { LoomStandardLibrary.reduceMotionOverride = nil }
        let document = try LoomCompiler.compile("""
        import effects
        state landed = false
        on go() { effects.fly("sticker:1", [20, 260, 20, 20], "status", ["then": "land", "size": 26]) }
        on land() { landed = true }
        ZStack(alignment: .topLeading) {
            Rect().fill("blue").frame(width: 40, height: 40).offset(x: 200, y: 40).id("status")
        }.frame(width: 300, height: 300)
        """, trust: .app)
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: .app, rendersInitially: false)
        let window = makeWindow(frame: view.frame, style: [.titled])
        view.adoptBacking(of: window)
        window.contentView = view
        defer { window.close() }
        let effect = TestOverlayEffect()
        var requested: (String, CGSize)?
        view.overlayEffects = { name, size in
            requested = (name, size)
            return effect
        }
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        view.runtime.handle("go", [])
        XCTAssertEqual(requested?.0, "sticker:1")
        XCTAssertEqual(requested?.1, CGSize(width: 26, height: 26))
        XCTAssertEqual(view.overlayEffectCount, 1)
        let target = view.rect(of: try XCTUnwrap(view.element(id: "status")))
        let path = LoomParabola.points(from: CGPoint(x: 30, y: 270), to: CGPoint(x: target.midX, y: target.midY), elevation: 50)
        XCTAssertGreaterThan(path[4].y, 270, "a flight to a target above bends down first, as the reaction flight does")
        for _ in 0..<6 { clock.advance() }
        let presented = try XCTUnwrap(effect.layer.presentation())
        let t = 6.0 / 60.0 / 0.2 * 9
        let i = Int(t), f = CGFloat(t - Double(i))
        let expected = CGPoint(x: path[i].x * (1 - f) + path[i + 1].x * f, y: path[i].y * (1 - f) + path[i + 1].y * f)
        XCTAssertEqual(presented.position.x, expected.x, accuracy: 0.5)
        XCTAssertEqual(presented.position.y, expected.y, accuracy: 0.5)
        XCTAssertFalse(view.runtime.value(of: "landed")?.isTruthy ?? true)
        for _ in 0..<8 { clock.advance() }
        drain()
        XCTAssertEqual(view.overlayEffectCount, 0, "the flying picture is removed on landing")
        XCTAssertNil(effect.layer.superlayer)
        XCTAssertTrue(view.runtime.value(of: "landed")?.isTruthy ?? false)
    }

    @MainActor func testPlayCentresTheEffectAtTheAnchorAndRemovesItWhenFinished() throws {
        let document = try LoomCompiler.compile("""
        import effects
        state done = 0
        on go() { effects.play("effect:9", "row", ["size": 80, "anchor": "trailing", "inset": 14, "then": "finished"]) }
        on finished() { done += 1 }
        ZStack(alignment: .topLeading) {
            Rect().fill("blue").frame(width: 200, height: 30).offset(x: 10, y: 100).id("row")
        }.frame(width: 300, height: 300)
        """, trust: .app)
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: .app, rendersInitially: false)
        let effect = TestOverlayEffect()
        view.overlayEffects = { _, _ in effect }
        let clock = try XCTUnwrap(LoomTestAnimationClock(view: view, framesPerSecond: 60))
        view.runtime.handle("go", [])
        let row = view.rect(of: try XCTUnwrap(view.element(id: "row")))
        XCTAssertEqual(effect.layer.frame, CGRect(x: row.maxX - 14 - 40, y: row.midY - 40, width: 80, height: 80))
        XCTAssertEqual(effect.played, 1)
        clock.advance()
        XCTAssertEqual(view.overlayEffectCount, 1)
        effect.finish?()
        drain()
        XCTAssertEqual(view.overlayEffectCount, 0)
        XCTAssertEqual(view.runtime.value(of: "done")?.asInt, 1)
        view.overlayEffects = nil
        view.runtime.handle("go", [])
        drain()
        XCTAssertEqual(view.runtime.value(of: "done")?.asInt, 2, "without an effect the completion still arrives")
    }

    @MainActor func testAnEffectWithoutAFiniteSizeOrInsetKeepsItsDefaults() throws {
        let document = try LoomCompiler.compile("""
        import effects
        state size = 0.0
        state inset = 0.0
        on go() { effects.play("effect:9", "row", ["size": size, "anchor": "leading", "inset": inset]) }
        ZStack(alignment: .topLeading) {
            Rect().fill("blue").frame(width: 200, height: 30).offset(x: 10, y: 100).id("row")
        }.frame(width: 300, height: 300)
        """, trust: .user)
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: .user)
        let effect = TestOverlayEffect()
        view.overlayEffects = { _, _ in effect }
        view.runtime.set("size", .double(.infinity))
        view.runtime.set("inset", .double(.nan))
        view.runtime.handle("go", [])
        let row = view.rect(of: try XCTUnwrap(view.element(id: "row")))
        XCTAssertEqual(effect.layer.frame, row.offsetBy(dx: -row.width / 2, dy: 0))
        XCTAssertEqual(view.overlayEffectCount, 1)
    }

    @MainActor func testReduceMotionSkipsTheFlight() throws {
        LoomStandardLibrary.reduceMotionOverride = true
        defer { LoomStandardLibrary.reduceMotionOverride = nil }
        let document = try LoomCompiler.compile("""
        import effects
        state landed = false
        on go() { effects.fly("sticker:1", [0, 0, 10, 10], "status", ["then": "land"]) }
        on land() { landed = true }
        Text("x").id("status")
        """, trust: .app)
        let view = LoomView(document: document, frame: NSRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        view.overlayEffects = { _, _ in TestOverlayEffect() }
        view.updateNow()
        view.runtime.handle("go", [])
        drain()
        XCTAssertEqual(view.overlayEffectCount, 0)
        XCTAssertTrue(view.runtime.value(of: "landed")?.isTruthy ?? false)
    }
    #endif
}

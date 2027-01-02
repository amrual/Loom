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

final class OverlayEffectTests: XCTestCase {
    func testOnlyANonemptyNameInstallsAHandler() {
        for value in [Value.null, .string("x"), .record([:]), .record(["then": .string("")])] {
            XCTAssertNil(LoomOverlayEffects.then(value))
        }
        XCTAssertEqual(LoomOverlayEffects.then(.record(["then": .string("land")])), "land")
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

    func testTheDirectPagePlaysAndFliesItsEffects() throws {
        LoomStandardLibrary.reduceMotionOverride = false
        defer { LoomStandardLibrary.reduceMotionOverride = nil }
        let document = try LoomCompiler.compile("""
        import effects
        state done = 0
        on play() { effects.play("effect:9", "row", ["size": 80, "anchor": "trailing", "inset": 14, "then": "finished"]) }
        on fly() { effects.fly("sticker:1", [20, 260, 20, 20], "row", ["then": "finished", "size": 26, "duration": 0.05]) }
        on finished() { done += 1 }
        ZStack(alignment: .topLeading) {
            Rect().fill("blue").frame(width: 200, height: 30).offset(x: 10, y: 100).id("row")
        }.frame(width: 300, height: 300)
        """, trust: .app)
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let app = LoomApplicationPage(id: "effects", document: document, context: context, initialState: [:], frame: CGRect(x: 0, y: 0, width: 300, height: 300), trust: .app)
        defer { app.page?.close() }
        XCTAssertTrue(app.platformView is LoomMacPageView)
        let host = try XCTUnwrap(app.platformView as? any LoomOverlayEffectHost)
        var effects: [(name: String, size: CGSize, effect: TestOverlayEffect)] = []
        host.overlayEffects = { effects.append(($0, $1, TestOverlayEffect())); return effects.last?.effect }
        app.startSources()
        host.updateNow()
        app.handle("play")
        let row = try XCTUnwrap(host.pageRect(id: "row")), played = try XCTUnwrap(effects.last?.effect)
        XCTAssertEqual(played.layer.frame, CGRect(x: row.maxX - 14 - 40, y: row.midY - 40, width: 80, height: 80))
        XCTAssertEqual(played.played, 1)
        XCTAssertEqual(host.overlayEffectCount, 1)
        played.finish?()
        drain()
        XCTAssertEqual(host.overlayEffectCount, 0)
        XCTAssertEqual(app.value(of: "done"), 1)
        app.handle("fly")
        let flown = try XCTUnwrap(effects.last)
        XCTAssertEqual(flown.name, "sticker:1")
        XCTAssertEqual(flown.size, CGSize(width: 26, height: 26))
        XCTAssertEqual((flown.effect.layer.animation(forKey: "position") as? CAKeyframeAnimation)?.values?.last as? CGPoint, CGPoint(x: row.midX, y: row.midY))
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        XCTAssertEqual(host.overlayEffectCount, 0)
        XCTAssertNil(flown.effect.layer.superlayer)
        XCTAssertEqual(app.value(of: "done"), 2)
        host.overlayEffects = nil
        app.handle("play")
        drain()
        XCTAssertEqual(app.value(of: "done"), 3)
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
        let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: .app, rendersInitially: false)
        let window = makeWindow(frame: view.frame, style: [.titled])
        view.renderer.space = LoomRasterSpace.of(window)
        window.contentView = view
        defer { window.close() }
        let effect = TestOverlayEffect()
        var requested: (String, CGSize)?
        view.overlayEffects = { name, size in
            requested = (name, size)
            return effect
        }
        let clock = view.frameClock
        clock.useManualTime(period: 1.0 / 60)
        view.runtime.handle("go", [])
        XCTAssertEqual(requested?.0, "sticker:1")
        XCTAssertEqual(requested?.1, CGSize(width: 26, height: 26))
        XCTAssertEqual(view.overlayEffectCount, 1)
        let target = view.rect(of: try XCTUnwrap(view.element(id: "status")))
        let path = LoomParabola.points(from: CGPoint(x: 30, y: 270), to: CGPoint(x: target.midX, y: target.midY), elevation: 50)
        XCTAssertGreaterThan(path[4].y, 270, "a flight to a target above bends down first, as the reaction flight does")
        for _ in 0..<6 { clock.advanceManual(to: clock.frameTarget + clock.framePeriod) }
        if effect.layer.presentation() == nil, let root = view.layer {
            _ = try? coreAnimationImage(of: root)
        }
        let presented = try XCTUnwrap(effect.layer.presentation())
        let t = 6.0 / 60.0 / 0.2 * 9
        let i = Int(t), f = CGFloat(t - Double(i))
        let expected = CGPoint(x: path[i].x * (1 - f) + path[i + 1].x * f, y: path[i].y * (1 - f) + path[i + 1].y * f)
        XCTAssertEqual(presented.position.x, expected.x, accuracy: 0.5)
        XCTAssertEqual(presented.position.y, expected.y, accuracy: 0.5)
        XCTAssertFalse(view.runtime.value(of: "landed")?.isTruthy ?? true)
        for _ in 0..<8 { clock.advanceManual(to: clock.frameTarget + clock.framePeriod) }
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
        let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: .app, rendersInitially: false)
        let effect = TestOverlayEffect()
        view.overlayEffects = { _, _ in effect }
        let clock = view.frameClock
        clock.useManualTime(period: 1.0 / 60)
        view.runtime.handle("go", [])
        let row = view.rect(of: try XCTUnwrap(view.element(id: "row")))
        XCTAssertEqual(effect.layer.frame, CGRect(x: row.maxX - 14 - 40, y: row.midY - 40, width: 80, height: 80))
        XCTAssertEqual(effect.played, 1)
        clock.advanceManual(to: clock.frameTarget + clock.framePeriod)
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
        let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: .user)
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
        let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 100, height: 100), trust: .app)
        view.overlayEffects = { _, _ in TestOverlayEffect() }
        view.updateNow()
        view.runtime.handle("go", [])
        drain()
        XCTAssertEqual(view.overlayEffectCount, 0)
        XCTAssertTrue(view.runtime.value(of: "landed")?.isTruthy ?? false)
    }
    #endif
}

import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class NativeSoftTransitionTests: HostedTransitionTestCase {
    static let behaviors = [
        "1. nativeSoftGrow@1.15/0.3 grows a hosted view from 1.15 on the TGUIKit soft spring (mass 3, stiffness 1000, damping 500, 0.5 s stretched to 0.3 s) with a 0.2 s fade-in",
        "2. nativeSoftGrow without a scale starts from 0.1",
        "3. shrink@0.75/0.2/easeOut leaves a hosted view with a 0.2 s fade and scale to 0.75 and removes it afterwards",
        "4. nativeSoftShrink leaves a hosted view on the soft spring with the 0.2 s fade",
        "5. springGrow and grow keep their own animations",
        "6. softGrow and softShrink on a hosted view keep their old behaviour: no appear animation and a plain fade out",
    ]

    static let soft = [(0, 0), (0.1, 0.2322305), (0.25, 0.6650152), (0.5, 0.94203836), (0.75, 0.9916581), (1, 1)]
    static let stiff = [(0, 0), (0.1, 0.38343042), (0.25, 0.97610474), (0.3625, 1.065227), (0.5, 1.0272145), (0.75, 0.99590236), (1, 1)]

    func testSoftGrowStartsFromTheScaleOnTheSoftSpring() throws {
        let view = try view("nativeSoftGrow@1.15/0.3|")
        open(view)
        let layer = try XCTUnwrap(made["page"]?.view.layer)
        let spring = try rows("loom.appear", layer, Self.behaviors[0])
        XCTAssertEqual(spring.path, "transform", Self.behaviors[0])
        XCTAssertEqual(spring.seconds, 0.3, accuracy: 0.0001, Self.behaviors[0])
        for (moment, progress) in Self.soft { XCTAssertEqual(spring.at(moment), 1.15 - 0.15 * progress, accuracy: 0.0015, Self.behaviors[0]) }
        let fade = try rows("loom.appearOpacity", layer, Self.behaviors[0])
        XCTAssertEqual(fade.at(0), 0, Self.behaviors[0])
        XCTAssertLessThan(fade.at(0.6), 1, Self.behaviors[0])
        XCTAssertEqual(fade.at(2.0 / 3), 1, accuracy: 0.0001, Self.behaviors[0])
    }

    func testSoftGrowDefaultsToTenPercent() throws {
        let view = try view("nativeSoftGrow|")
        open(view)
        let layer = try XCTUnwrap(made["page"]?.view.layer)
        XCTAssertEqual(try rows("loom.appear", layer, Self.behaviors[1]).at(0), 0.1, accuracy: 0.0001, Self.behaviors[1])
    }

    func testShrinkLeavesWithTheBetaFadeAndScale() throws {
        let view = try view("nativeSoftGrow@1.15/0.3|shrink@0.75/0.2/easeOut")
        open(view)
        let page = try XCTUnwrap(made["page"])
        RunLoop.main.run(until: Date().addingTimeInterval(0.4))
        close(view)
        XCTAssertTrue(page.view.superview === view, Self.behaviors[2])
        let layer = try XCTUnwrap(page.view.layer)
        let fade = try rows("loom.retire", layer, Self.behaviors[2]), shrink = try rows("loom.retireScale", layer, Self.behaviors[2])
        XCTAssertEqual(fade.at(1), 0, accuracy: 0.0001, Self.behaviors[2])
        XCTAssertEqual(shrink.at(1), 0.75, accuracy: 0.0001, Self.behaviors[2])
        for seconds in [fade.seconds, shrink.seconds] { XCTAssertEqual(seconds, 0.2, accuracy: 0.0001, Self.behaviors[2]) }
        waitUntilRemoved(page.view)
        XCTAssertNil(page.view.superview, Self.behaviors[2])
        XCTAssertNil(layer.animation(forKey: "loom.retire"), Self.behaviors[2])
        XCTAssertNil(layer.animation(forKey: "loom.retireScale"), Self.behaviors[2])
    }

    func testSoftShrinkLeavesOnTheSoftSpring() throws {
        let view = try view("|nativeSoftShrink@0.75/0.3")
        open(view)
        let page = try XCTUnwrap(made["page"])
        RunLoop.main.run(until: Date().addingTimeInterval(0.4))
        close(view)
        let layer = try XCTUnwrap(page.view.layer)
        let fade = try rows("loom.retire", layer, Self.behaviors[3]), spring = try rows("loom.retireScale", layer, Self.behaviors[3])
        XCTAssertEqual(fade.at(0), 1, Self.behaviors[3])
        XCTAssertGreaterThan(fade.at(0.6), 0, Self.behaviors[3])
        XCTAssertEqual(fade.at(2.0 / 3), 0, accuracy: 0.0001, Self.behaviors[3])
        XCTAssertEqual(spring.seconds, 0.3, accuracy: 0.0001, Self.behaviors[3])
        for (moment, progress) in Self.soft { XCTAssertEqual(spring.at(moment), 1 - 0.25 * progress, accuracy: 0.0015, Self.behaviors[3]) }
    }

    func testSpringGrowKeepsItsSpring() throws {
        let view = try view("springGrow@1.15/0.3|")
        open(view)
        let layer = try XCTUnwrap(made["page"]?.view.layer)
        let spring = try rows("loom.appear", layer, Self.behaviors[4])
        for (moment, progress) in Self.stiff { XCTAssertEqual(spring.at(moment), 1.15 - 0.15 * progress, accuracy: 0.0015, Self.behaviors[4]) }
    }

    func testPlainSoftGrowStaysANoOpForHostedViews() throws {
        let view = try view("softGrow@1.15/0.3|softShrink@0.75/0.3")
        open(view)
        let page = try XCTUnwrap(made["page"])
        let layer = try XCTUnwrap(page.view.layer)
        XCTAssertNil(layer.animation(forKey: "loom.appear"), Self.behaviors[5])
        XCTAssertNil(layer.animation(forKey: "loom.appearOpacity"), Self.behaviors[5])
        close(view)
        XCTAssertNotNil(layer.animation(forKey: "loom.retire"), Self.behaviors[5])
        XCTAssertNil(layer.animation(forKey: "loom.retireScale"), Self.behaviors[5])
    }

    func testAViewThatLeavesWhileItEntersGoesOnFromWhatIsShown() throws {
        let enters = ["loom.appear", "loom.appearOpacity"]
        for (transition, enters, exits) in [("grow@0.2/0.4/linear|shrink@0.2/0.4/linear", enters, ["loom.retire", "loom.retireScale"]),
                                            ("slideLeftFade@40/0.4/linear|fade/0.4/linear", enters, ["loom.retire", "loom.retireSlide"]), ("|fade/0.4/linear", [], ["loom.retire"])] {
            let view = try view(transition), control = EmptyControl(layerBacked: true), layer = try XCTUnwrap(control.view.layer)
            keepWindow(view, frame: NSRect(x: -20000, y: -20000, width: 300, height: 300)).orderBack(nil)
            view.media = { _, _ in control }
            for (step, seconds, keys) in [(open, 0.1, enters), (close, 0.05, exits), (open, 0.05, enters)] {
                step(view)
                RunLoop.main.run(until: Date().addingTimeInterval(seconds))
                XCTAssertEqual(layer.animationKeys()?.sorted() ?? [], keys, transition)
                if keys.isEmpty { XCTAssertEqual(layer.presentation()?.opacity, 1, transition) }
                for key in keys {
                    let shown = try XCTUnwrap(layer.presentation()), track = try rows(key, layer), since = CACurrentMediaTime() - (layer.animation(forKey: key)?.beginTime ?? 0)
                    let value = track.path == "opacity" ? Double(shown.opacity) : track.path == "position" ? shown.position.x - layer.position.x : shown.transform.m11
                    XCTAssertEqual(value, track.at(since / track.seconds), accuracy: track.path == "position" ? 2 : 0.05, "\(transition) \(key)")
                }
            }
            RunLoop.main.run(until: Date().addingTimeInterval(0.5))
            XCTAssertTrue(control.view.superview === view, transition)
            XCTAssertNil(layer.animationKeys(), transition)
        }
    }

    private final class CountedView: NSView {
        final class Layer: CALayer {
            var added: [String] = []
            override func add(_ animation: CAAnimation, forKey key: String?) { added.append(key ?? ""); super.add(animation, forKey: key) }
        }
        override func makeBackingLayer() -> CALayer { Layer() }
    }

    func testAViewIsHandedItsMotionOnceInEveryPageAndNothingIsComputedWhileItPlays() throws {
        for list in ["", "ScrollView { List(spacing: 0) { for row in [1, 2] key row { Text(\"row\") } } }.frame(width: 300, height: 100)"] {
            for follows in [false, true] {
                let view = try openPage("""
                state open = false
                ZStack(alignment: .topLeading) {
                    \(list)
                    if open { VStack { Media("page").frame(width: 50, height: 20) }.transition("slideRightFade@40/0.4/spring|slideBottomFade@60/0.4/spring") }
                }.frame(width: 300, height: 300)
                """, width: 300, height: 300), hosted = CountedView(frame: NSRect(x: 0, y: 0, width: 50, height: 20)), name = "\(list) \(follows)"
                keepWindow(view, frame: NSRect(x: -20000, y: -20000, width: 300, height: 300)).orderBack(nil)
                hosted.wantsLayer = true
                let layer = try XCTUnwrap(hosted.layer as? CountedView.Layer)
                view.media = { _, _ in LoomHostedControl(hosted, opacity: follows, motion: follows, transforms: follows, keepsSize: true) }
                view.updateNow()
                for (step, keys, ends) in [(open, ["loom.appear", "loom.appearOpacity"], [40.0, 0]), (close, ["loom.retire", "loom.retireSlide"], [0, 60])] {
                    layer.added = []
                    let before = view.renderPasses
                    step(view)
                    XCTAssertGreaterThan(view.renderPasses, before, name)
                    let after = view.renderPasses
                    let slide = try rows(keys.first { $0 != "loom.retire" }!, layer, name)
                    XCTAssertEqual([slide.at(0), slide.at(1)], ends, name)
                    RunLoop.main.run(until: Date().addingTimeInterval(0.1))
                    XCTAssertTrue(hosted.superview === view, name)
                    RunLoop.main.run(until: Date().addingTimeInterval(0.6))
                    XCTAssertEqual(view.renderPasses, after, name)
                    XCTAssertFalse(view.frameClock.isRunning, name)
                    view.updateNow()
                    XCTAssertEqual(layer.added.sorted(), keys, name)
                    XCTAssertEqual(hosted.superview === view, keys[0] == "loom.appear", name)
                }
            }
        }
    }

    private final class Moved: NSView {
        var moves: [String] = []

        override func animator() -> Self {
            let context = NSAnimationContext.current, points = (1 ... 2).map { index in
                var point: [Float] = [0, 0]
                context.timingFunction?.getControlPoint(at: index, values: &point)
                return point.map { String(format: "%.2f", $0) }.joined(separator: " ")
            }
            moves.append(String(format: "%.0f %.2f ", frame.minX, context.duration) + points.joined(separator: " "))
            return self
        }
    }

    func testAHostedViewMovesOnTheTimesOfItsOwnAnimation() throws {
        let easeInOut = "0.42 0.00 0.58 1.00"
        let cases = [
            ("", "0 0.20 \(easeInOut)"),
            (".animation(0.35)", "0 0.35 \(easeInOut)"),
            (".animation(duration: 0.35, curve: \"easeIn\")", "0 0.35 0.42 0.00 1.00 1.00"),
            (".animation(duration: 0.35, curve: [0.1, 0.2, 0.3, 0.4])", "0 0.35 0.10 0.20 0.30 0.40"),
            (".animation(mass: 3, stiffness: 1000, damping: 500, springDuration: 0.5, duration: 0.45)", "0 0.45 \(easeInOut)"),
        ]
        for (animation, moves) in cases {
            let hosted = Moved(frame: NSRect(x: 0, y: 0, width: 50, height: 20))
            hosted.wantsLayer = true
            let view = try hostedPage("""
            state left = 0
            ZStack(alignment: .topLeading) {
                Media("page").frame(width: 50, height: 20).transition("fade|fade")\(animation).margin(leading: left)
            }.frame(width: 300, height: 300, alignment: .topLeading)
            """) { _, _ in LoomHostedControl(hosted, keepsSize: true) }
            hosted.moves = []
            view.runtime.set("left", .int(40)); view.updateNow()
            XCTAssertEqual(hosted.frame.minX, 40, animation)
            XCTAssertFalse(hosted.layer?.animation(forKey: "position") is CASpringAnimation, animation)
            XCTAssertEqual(hosted.moves, [moves], animation)
        }
    }
}

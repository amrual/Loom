import AppKit
import LoomCore
import LoomCoreAnimationCA
@testable import LoomUI
import XCTest

final class HostedMotionTests: XCTestCase {
    override func setUp() {
        super.setUp()
        LoomLayerPresentation.evaluatesAnimations = true
    }

    override func tearDown() {
        LoomLayerPresentation.evaluatesAnimations = false
        super.tearDown()
    }

    func testHostedMediaAndGradientTracks() throws {
        let layer = CAGradientLayer()
        layer.colors = [CGColor(gray: 0, alpha: 1), CGColor(gray: 1, alpha: 1)]
        let spec: Value = ["duration": 0.9, "params": ["endX": [0, 1], "endY": [0, 2]], "gradientStops": [[0, 0], [0, 1]]]
        XCTAssertTrue(LoomHostedKeyframes.run(spec, on: layer, key: "r"))
        XCTAssertEqual(layer.endPoint, CGPoint(x: 1, y: 2))
        XCTAssertEqual(layer.locations, [0, 1])
        XCTAssertEqual(layer.animation(forKey: "r.gradientStops")?.duration, 0.9)
        LoomHostedKeyframes.transition(["transition": "fade", "duration": 0.25], on: layer, key: "fade")
        XCTAssertEqual((layer.animation(forKey: kCATransition) as? CATransition)?.type, .fade)
        let context = try XCTUnwrap(CGContext(data: nil, width: 4, height: 4, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        let frames = try [XCTUnwrap(context.makeImage()), XCTUnwrap(context.makeImage())]
        LoomHostedKeyframes.sequence(["duration": 2, "repeat": true, "offset": 0.5], frames: frames, on: layer, key: "sprite")
        let animation = try XCTUnwrap(layer.animation(forKey: "sprite") as? CAKeyframeAnimation)
        XCTAssertEqual(animation.calculationMode, .discrete)
        XCTAssertEqual(animation.timeOffset, 0.5)
        XCTAssertEqual(animation.repeatCount, .infinity)
        LoomHostedKeyframes.sequence(["frame": 1], frames: frames, on: layer, key: "sprite")
        XCTAssertNil(layer.animation(forKey: "sprite"))
        XCTAssertTrue(layer.contents as AnyObject === frames[1])
    }

    func testAbsoluteHostedGeometryUsesLayerCoordinatesAndTheSameClock() throws {
        let layer = CALayer()
        let start = CACurrentMediaTime()
        let motion: Value = ["absolute": true, "since": .double(start), "duration": 0.3,
                             "x": [1, 2], "y": [3, 4], "width": [10, 20], "height": [14, 24],
                             "matrix": [[1, 0, 0, 1, 0, 0], [2, 0, 0, 2, 3, 4]], "opacity": [0, 1], "opacityCurve": "easeOut", "curves": ["easeIn"]]
        XCTAssertTrue(LoomHostedKeyframes.run(motion, on: layer, key: "test"))
        func track(_ name: String) throws -> CAKeyframeAnimation {
            let track = try XCTUnwrap(layer.animation(forKey: "test." + name) as? CAKeyframeAnimation)
            XCTAssertFalse(track.isAdditive)
            XCTAssertEqual(track.timingFunctions, [CAMediaTimingFunction(name: name == "opacity" ? .easeOut : .easeIn)])
            XCTAssertEqual(track.beginTime, start, accuracy: 0.0001)
            return track
        }
        XCTAssertEqual(try (track("position").values?.last as? NSValue)?.pointValue, CGPoint(x: 2, y: 4))
        XCTAssertEqual(try (track("bounds").values?.last as? NSValue)?.rectValue.size, CGSize(width: 20, height: 24))
        XCTAssertEqual(try (track("transform").values?.last as? NSValue)?.caTransform3DValue.m41, 3)
        XCTAssertEqual(try (track("opacity").values?.first as? NSNumber)?.doubleValue, 0)
    }

    func testFollowerInstallsKeepsShiftsAndStops() throws {
        let content = CALayer()
        let layer = CALayer()
        content.addSublayer(layer)
        let follower = LoomGlideFollower(key: "follow")
        XCTAssertEqual(follower.follow(layer, times: [10, 11], values: [0, 0.001], base: 0, content: content), .stopped)
        XCTAssertNil(layer.animation(forKey: "follow"))

        XCTAssertEqual(follower.follow(layer, times: [10, 10.5, 11], values: [0, 20, 40], base: 100, content: content), .installed)
        let glide = try XCTUnwrap(layer.animation(forKey: "follow") as? CAKeyframeAnimation)
        XCTAssertTrue(glide.isAdditive)
        XCTAssertEqual(glide.fillMode, .both)
        XCTAssertEqual(glide.beginTime, 10)
        XCTAssertEqual(glide.duration, 1)
        XCTAssertEqual(glide.keyTimes?.map(\.doubleValue), [0, 0.5, 1])
        XCTAssertEqual(follower.follow(layer, times: [10, 10.5, 11], values: [0, 20, 40], base: 100, content: content), .kept)

        XCTAssertEqual(follower.follow(layer, times: [10, 10.5, 11], values: [-10, 10, 30], base: 110, content: content), .shifted)
        let shift = try XCTUnwrap(layer.animation(forKey: "follow.shift") as? CABasicAnimation)
        XCTAssertEqual((shift.fromValue as? NSValue)?.pointValue, NSPoint(x: 0, y: -10))
        XCTAssertEqual(shift.beginTime, 10)

        XCTAssertEqual(follower.follow(layer, times: [10, 11], values: [0, 5], base: 0, content: content), .installed)
        XCTAssertNil(layer.animation(forKey: "follow.shift"))
        follower.stop(layer)
        XCTAssertNil(layer.animation(forKey: "follow"))
        XCTAssertTrue(follower.isEmpty)
    }

    func testHostedKeyframesRunADocumentTimelineOnAHostLayer() throws {
        let layer = CALayer()
        layer.bounds = CGRect(x: 0, y: 0, width: 36, height: 36)
        let spec: Value = ["y": [30, -4, 0], "times": [0, 0.4, 1], "duration": 0.2, "timelineCurve": "easeOut"]
        XCTAssertTrue(LoomHostedKeyframes.run(spec, on: layer, key: "move"))
        let move = try XCTUnwrap(layer.animation(forKey: "move") as? CAKeyframeAnimation)
        XCTAssertEqual(move.keyPath, "position")
        XCTAssertTrue(move.isAdditive)
        XCTAssertEqual(move.values?.compactMap { ($0 as? NSValue)?.pointValue.y }, [30, -4, 0])
        XCTAssertEqual(move.keyTimes?.map(\.doubleValue), [0, 0.4, 1])
        XCTAssertEqual(move.timingFunction, CAMediaTimingFunction(name: .easeOut))
        XCTAssertNil(move.timingFunctions)
        XCTAssertEqual(move.duration, 0.2)

        var completions = 0
        let held: Value = ["opacity": [0.8, 0], "duration": 0.2, "curve": "easeOut", "keep": true]
        XCTAssertTrue(LoomHostedKeyframes.run(held, on: layer, key: "opacity", completion: { completions += 1 }))
        let fade = try XCTUnwrap(layer.animation(forKey: "opacity") as? CAKeyframeAnimation)
        XCTAssertFalse(fade.isRemovedOnCompletion)
        XCTAssertEqual(fade.fillMode, .forwards)
        XCTAssertEqual(fade.timingFunctions, [CAMediaTimingFunction(name: .easeOut)])
        fade.delegate?.animationDidStop?(fade, finished: true)
        fade.delegate?.animationDidStop?(fade, finished: false)
        XCTAssertEqual(completions, 1)

        XCTAssertTrue(LoomHostedKeyframes.run(["opacity": [0, 1], "delay": 0.4, "duration": 0.35], on: layer, key: "late"))
        let late = try XCTUnwrap(layer.animation(forKey: "late") as? CAKeyframeAnimation)
        XCTAssertEqual(late.fillMode, .backwards)
        XCTAssertGreaterThan(late.beginTime, layer.convertTime(CACurrentMediaTime(), from: nil) + 0.3)

        XCTAssertFalse(LoomHostedKeyframes.run(["opacity": [0, 1], "duration": 0], on: layer, key: "none"))
    }

    func testPresentationEvaluatesUncommittedAndPausedAnimations() {
        let root = CALayer(); root.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
        let content = CALayer(); content.frame = CGRect(x: 0, y: 0, width: 300, height: 300)
        root.addSublayer(content)
        let row = CALayer(); row.frame = CGRect(x: 10, y: 100, width: 200, height: 40)
        content.addSublayer(row)

        let slide = LoomRowMotion.slide(from: CGPoint(x: 0, y: 30), duration: 0.2, timing: CAMediaTimingFunction(name: .easeOut))
        row.add(slide, forKey: "slide")
        XCTAssertEqual(LoomLayerPresentation.frame(of: row, in: root), CGRect(x: 10, y: 130, width: 200, height: 40))

        let glide = CABasicAnimation("position", from: NSValue(point: NSPoint(x: 0, y: -50)), to: NSValue(point: NSPoint(x: 0, y: -50)), seconds: 10)
        glide.isAdditive = true
        content.add(glide, forKey: "glide")
        XCTAssertEqual(LoomLayerPresentation.frame(of: row, in: root)?.minY, 80)
        XCTAssertEqual(LoomLayerPresentation.frame(of: row, in: root, through: content)?.minY, 130)

        content.removeAnimation(forKey: "glide")
        row.add(glide, forKey: LoomRowMotionRuntimePlan.glideKey)
        XCTAssertEqual(LoomRowMotion.frame(of: row, presented: true, in: root)?.minY, 130)
        let grow = CABasicAnimation("bounds", from: NSValue(rect: CGRect(x: 0, y: 0, width: 200, height: 40)), to: NSValue(rect: CGRect(x: 0, y: 0, width: 200, height: 80)))
        let group = CAAnimationGroup()
        group.animations = [grow]
        group.duration = 0.2
        group.speed = 0
        group.timeOffset = 0.1
        group.fillMode = .both
        let mask = CALayer()
        mask.bounds = CGRect(x: 0, y: 0, width: 200, height: 80)
        mask.add(group, forKey: "clip")
        XCTAssertEqual(LoomLayerPresentation.shownBounds(of: mask)?.height ?? 0, 60, accuracy: 0.001)
        group.timingFunction = CAMediaTimingFunction(name: .easeOut)
        mask.add(group, forKey: "clip")
        XCTAssertGreaterThan(LoomLayerPresentation.shownBounds(of: mask)?.height ?? 0, 60)
        XCTAssertLessThan(LoomLayerPresentation.shownBounds(of: mask)?.height ?? 0, 80)
    }

    func testCubeTurnRemovesStaleFadeWhenOpacityDoesNotChange() {
        let layer = CALayer()
        LoomCubeTurn.settle(layer, from: 0, to: 1, fade: (0.2, 1)) { _ in .identity }
        XCTAssertNotNil(layer.animation(forKey: LoomCubeTurn.key))
        XCTAssertNotNil(layer.animation(forKey: LoomCubeTurn.fadeKey))
        LoomCubeTurn.settle(layer, from: 0, to: 1, fade: (1, 1)) { _ in .identity }
        XCTAssertNotNil(layer.animation(forKey: LoomCubeTurn.key))
        XCTAssertNil(layer.animation(forKey: LoomCubeTurn.fadeKey))
    }
}

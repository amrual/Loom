import AppKit
import QuartzCore
import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class LayerHelpersTests: XCTestCase {
    func testPluginPosesScaleBeforeMovingAndTransactionsRestoreTheirActions() {
        let pose = LoomPluginLayerPose.scale(x: 2, y: 3, movedBy: CGPoint(x: -40, y: 15))
        XCTAssertEqual([pose.m11, pose.m22, pose.m33, pose.m41, pose.m42, pose.m43], [2, 3, 1, -40, 15, 0])
        XCTAssertTrue(CATransform3DEqualToTransform(LoomPluginLayerPose.scale(x: -1, y: 1), CATransform3DMakeScale(-1, 1, 1)))
    }

    private func assertSuppressesActions(_ delegate: CALayerDelegate?, file: StaticString = #filePath, line: UInt = #line) throws {
        let resolved = try XCTUnwrap(delegate, file: file, line: line)
        let probe = CALayer()
        for key in ["position", "bounds", "contents", "opacity", "sublayers"] {
            let action = resolved.action?(for: probe, forKey: key)
            XCTAssertTrue(action is NSNull, "expected NSNull for \(key)", file: file, line: line)
        }
    }

    func testQuietAndActionlessLayerDelegatesSuppressImplicitActions() throws {
        let layer = LoomLensLayers.plain()
        if let blur = LoomVariableBlur(radius: 12) {
            try assertSuppressesActions(blur.layer.delegate)
        }
        try assertSuppressesActions(layer.delegate)
        XCTAssertTrue(layer.delegate === LoomActionlessDelegate.shared)
    }

    func testMagnifyViewFloorsMagnifiedSizeToBackingPixels() {
        let content = NSView(frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        let magnify = LoomMagnifyView(content, contentSize: NSSize(width: 101.3, height: 79.7))
        magnify.frame = NSRect(x: 0, y: 0, width: 200, height: 200)
        magnify.add(magnify: 0.33, for: NSPoint(x: 100, y: 100), animated: false)
        let scale = NSScreen.main?.backingScaleFactor ?? 2
        let expectedWidth = floor(101.3 * 1.33 * scale) / scale
        let expectedHeight = floor(79.7 * 1.33 * scale) / scale
        XCTAssertEqual(content.frame.width, expectedWidth, accuracy: 1e-6)
        XCTAssertEqual(content.frame.height, expectedHeight, accuracy: 1e-6)
    }

    func testCellMovesReuseTheTemplateWithoutChangingAnInstalledAnimation() throws {
        let layer = LoomLayer()
        let curve = LoomCurve(kind: .timing("easeOut"), duration: 0.25, delay: 0)
        let first = NSValue(point: CGPoint(x: 1, y: 2))
        let next = NSValue(point: CGPoint(x: 3, y: 4))
        let move = try XCTUnwrap(
            LoomSharedMove.additivePosition.animation(from: first, curve: curve) as? CABasicAnimation)
        layer.add(move, forKey: "position")
        XCTAssertTrue(LoomSharedMove.additivePosition.animation(from: next, curve: curve) === move)
        XCTAssertEqual(move.fromValue as? NSValue, next)
        XCTAssertEqual(
            (layer.animation(forKey: "position") as? CABasicAnimation)?.fromValue as? NSValue, first
        )
        let spring = LoomCurve.spring(response: 0.4, bounce: 0.2)
        XCTAssertTrue(
            LoomSharedMove.additivePosition.animation(from: next, curve: spring) is CASpringAnimation)
        var delayed = curve
        delayed.delay = 0.1
        let group = LoomSharedMove.additivePosition.animation(from: first, curve: delayed)
        XCTAssertTrue(group is CAAnimationGroup)
        XCTAssertFalse(group === LoomSharedMove.additivePosition.animation(from: next, curve: delayed))
    }

    func testANewPictureFadesInForAFifthOfASecond() throws {
        let layer = CALayer()
        layer.animateContents()
        XCTAssertEqual(layer.animationKeys(), ["contents"])
        let fade = try XCTUnwrap(layer.animation(forKey: "contents") as? CABasicAnimation)
        XCTAssertEqual(fade.keyPath, "contents")
        XCTAssertEqual(fade.duration, 0.2)
        layer.animateContents()
        XCTAssertEqual(layer.animationKeys(), ["contents"])
    }

    func testAnAppliedAnimationStartsWhereItIsToldOrWhereTheLayerIsShown() throws {
        let layer = CALayer(), curve = LoomCurve.timed(.named("easeOut"), duration: 0.2, delay: 0)
        layer.position = CGPoint(x: 7, y: 9)
        layer.apply(curve, keyPath: "position", from: CGPoint(x: 1, y: 2), to: CGPoint.zero, additive: true)
        layer.apply(curve, keyPath: "position", to: CGPoint(x: 30, y: 9), key: "on", removeOnCompletion: false)
        let told = try XCTUnwrap(layer.animation(forKey: "position") as? CABasicAnimation), on = try XCTUnwrap(layer.animation(forKey: "on") as? CABasicAnimation)
        XCTAssertEqual([told.fromValue as? CGPoint, on.fromValue as? CGPoint, on.toValue as? CGPoint], [CGPoint(x: 1, y: 2), CGPoint(x: 7, y: 9), CGPoint(x: 30, y: 9)])
        XCTAssertEqual([told.isAdditive, told.isRemovedOnCompletion, on.isAdditive, on.isRemovedOnCompletion], [true, true, false, false])
        XCTAssertEqual([told.duration, on.duration], [0.2, 0.2])
    }

    func testSpringsSettleWhenCoreAnimationSaysSo() {
        for (mass, stiffness) in [(1.0, 1.0), (1, 100), (3, 1000), (2, 50), (10, 631.65)] {
            for ratio in [0.01, 0.3, 0.7, 0.95, 0.9999, 1, 1.5, 4] {
                let spring = CASpringAnimation(keyPath: "opacity"), damping = ratio * 2 * sqrt(stiffness * mass)
                (spring.mass, spring.stiffness, spring.damping) = (CGFloat(mass), CGFloat(stiffness), CGFloat(damping))
                XCTAssertEqual(LoomCurve.settlingDuration(mass: mass, stiffness: stiffness, damping: damping) / spring.settlingDuration, 1, accuracy: 1e-6, "\(mass) \(stiffness) \(ratio)")
            }
        }
    }
}

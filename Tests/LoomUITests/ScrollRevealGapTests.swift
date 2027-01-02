import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ScrollRevealGapTests: XCTestCase {
    private func stage() throws -> (LoomMacPageView, Element) {
        let view = try rendered("""
        state rows = range(200)
        ScrollView { List(spacing: 0) { for r in rows key r { Rect().frame(height: 40).fillWidth().id("r-\\(r)") } } }.id("s")
        """, width: 200, height: 300, trust: .app)
        let scroll = try XCTUnwrap(view.element(id: "s"))
        return (view, scroll)
    }

    func testARevealGlidesOnTheSharedCurveAndItsLightWaitsForARowFarAway() throws {
        for (id, near) in [("r-6", true), ("r-150", false)] {
            let (view, scroll) = try stage()
            XCTAssertTrue(view.reveal(id: id, animated: true, flash: true))
            XCTAssertEqual(scroll.scrollOffset.y, near ? 110 : 5870)
            let row = try XCTUnwrap(view.attachmentLayers(id: id).first)
            let content = try XCTUnwrap(sequence(first: row) { $0.superlayer }.first { $0.animationKeys()?.contains { $0.hasPrefix(LoomRevealMotion.key) } == true })
            let key = try XCTUnwrap(content.animationKeys()?.first { $0.hasPrefix(LoomRevealMotion.key) })
            let glide = try XCTUnwrap(content.animation(forKey: key) as? CABasicAnimation), spring = glide as? CASpringAnimation
            XCTAssertEqual(glide.keyPath, "position")
            XCTAssertTrue(glide.isAdditive)
            XCTAssertEqual(glide.duration / Double(glide.speed), 0.35, accuracy: 0.0001)
            XCTAssertEqual(spring.map { [$0.mass, $0.stiffness, $0.damping, $0.duration] }, near ? [3, 1000, 500, 0.5] : nil)
            var points: [Float] = [0, 0]
            glide.timingFunction?.getControlPoint(at: 1, values: &points)
            if !near { XCTAssertEqual(points, [0.5, 1 + 0.4 / 3]) }
            let light = try XCTUnwrap(view.content.sublayers?.first { $0.name == LoomRevealMotion.flashName })
            XCTAssertEqual(light.backgroundColor?.alpha ?? 0, 0.4, accuracy: 0.001)
            XCTAssertEqual(light.animation(forKey: "opacity")?.fillMode, near ? .forwards : .both)
        }
    }
}

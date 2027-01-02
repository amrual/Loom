import AppKit
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ShaderScatterTests: XCTestCase {
    private func image(width: Int, height: Int, _ color: (Int, Int) -> CGColor) throws -> CGImage {
        let ctx = try XCTUnwrap(LoomShaderState.context(width, height))
        for y in 0..<height {
            for x in 0..<width {
                ctx.setFillColor(color(x, y))
                ctx.fill(CGRect(x: x, y: height - 1 - y, width: 1, height: 1))
            }
        }
        return try XCTUnwrap(ctx.makeImage())
    }

    private let red = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
    private let blue = CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1)
    private let clear = CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 0)

    private func scatter(_ source: CGImage, _ args: String, time: Float) throws -> [UInt8] {
        let page = try ShadedPage("Rect().fill(\"#fff\").layerEffect(\"scatter\", \(args))", width: CGFloat(source.width), height: CGFloat(source.height))
        return bytes(try page.state.picture(over: shaderTexture(source), time: time))
    }

    private func alpha(_ pixels: [UInt8], width: Int, _ x: Int, _ y: Int) -> UInt8 { pixels[(y * width + x) * 4 + 3] }

    func testBlocksStayInPlaceUntilTheFrontReachesThem() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let source = try image(width: 32, height: 32) { x, _ in x < 16 ? self.red : self.blue }
        let args = "[4], [1], [1, 0], [], [], [0.1, 0.1]"
        XCTAssertEqual(try scatter(source, args, time: 0), bytes(source))
        let early = try scatter(source, args, time: 0.3)
        XCTAssertEqual(alpha(early, width: 32, 1, 16), 0, "the left edge has left")
        XCTAssertEqual(Array(early[(16 * 32 + 30) * 4 ..< (16 * 32 + 30) * 4 + 4]), [0, 0, 255, 255], "the right edge waits")
        XCTAssertTrue(try scatter(source, args, time: 2).allSatisfy { $0 == 0 }, "every block is gone after its life")
    }

    func testBlocksFlyWithTheWindAndFade() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let source = try image(width: 32, height: 32) { x, y in (12..<16).contains(x) && (16..<20).contains(y) ? self.red : self.clear }
        let args = "[4], [], [1], [], [0, -40], [1, 1, 0.2]"
        let shown = try scatter(source, args, time: 0.5)
        let ink = (0..<(32 * 32)).filter { shown[$0 * 4 + 3] > 0 }
        XCTAssertFalse(ink.isEmpty)
        XCTAssertTrue(ink.allSatisfy { (11..<15).contains($0 / 32) && shown[$0 * 4 + 3] < 255 }, "\(ink)")
    }

    func testARadialFrontLeavesTheCentreFirst() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let source = try image(width: 32, height: 32) { _, _ in self.red }
        let args = "[4], [1], [16, 16, 1], [], [], [0.1, 0.1]"
        let shown = try scatter(source, args, time: 0.3)
        XCTAssertEqual(alpha(shown, width: 32, 16, 16), 0)
        XCTAssertEqual(alpha(shown, width: 32, 0, 0), 255)
    }

    func testTransparentContentDrawsNoBlocks() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let source = try image(width: 16, height: 16) { _, _ in self.clear }
        XCTAssertTrue(try scatter(source, "[1], [], [], [80]", time: 0.2).allSatisfy { $0 == 0 })
    }

    @MainActor func testAnEffectMadeBeforeItIsOnScreenKeepsDrawing() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile(##"Rect().fill("#FF0000").frame(width: 8, height: 4).layerEffect("scatter", [2], [0.5], animated: true).id("target")"##, trust: .app)
        let host = LoomLayerHost(document: document, theme: .light, initialState: [:], size: CGSize(width: 8, height: 4), trust: .app, scale: 2)
        host.updateNow()
        let shader = try XCTUnwrap((host.element(id: "target")?.renderObject as? LoomLayer)?.shader)
        LoomShaders.ignoresVisibility = true
        defer { LoomShaders.ignoresVisibility = false }
        let deadline = Date(timeIntervalSinceNow: 3)
        while shader.draws < 5, Date() < deadline { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertGreaterThanOrEqual(shader.draws, 5)
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testAnElementCountsTheShaderFramesItShows() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile(##"Rect().fill("#FF0000").frame(width: 8, height: 4).layerEffect("scatter", [2], [0.5], animated: true).id("target")"##, trust: .app)
        let view = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 8, height: 4), trust: .app, rendersInitially: false)
        let clock = view.frameClock
        clock.useManualTime(period: 1.0 / 60)
        view.updateNow()
        let target = try XCTUnwrap(view.mountedLayer("target")?.shader)
        target.useManualTime(clock)
        clock.advanceManual(to: clock.frameTarget + clock.framePeriod)
        let before = target.shown
        for _ in 0..<4 {
            clock.advanceManual(to: clock.frameTarget + clock.framePeriod)
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
        }
        XCTAssertGreaterThan(target.shown, before)
    }
    #endif
}

import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class EffectBudgetPageTests: XCTestCase {
    private static let box = "Rect().fill(\"#ff0000\").frame(width: 100, height: 100)"
    private static let dust = "Particles(birthRate: 40, lifetime: 1).frame(width: 20, height: 20).offset(x: 150, y: 150)"

    private func emitters(_ layer: CALayer) -> [CAEmitterLayer] {
        ((layer as? CAEmitterLayer).map { [$0] } ?? []) + (layer.sublayers ?? []).flatMap(emitters)
    }

    private func check(_ name: String, particles: Bool, budget: LoomEffectBudget?, setAfterRender: Bool = false) throws {
        let (view, window) = try directView(particles: particles, trust: .app, budget: budget, setAfterRender: setAfterRender)
        defer { window.close() }
        let found = emitters(try XCTUnwrap(view.layer))
        let burstAnimation = found.first?.animation(forKey: LoomPageLayers.burstKey)
        let colour = try directPixel(view)
        print("effect budget page \(name): live \(view.isLive == true), pixel \(colour), emitters \(found.map { "birthRate \($0.birthRate) burst \(burstAnimation?.duration ?? -1)" })")
        XCTAssertEqual(view.isLive, true, "\(name): no page draws it")
        XCTAssertGreaterThan(colour[0], 200, name)
        XCTAssertLessThan(colour[1], 80, name)
        // Without a budget the page draws these dots itself; under one Core Animation emits them, held to it.
        XCTAssertEqual(found.count, particles && budget != nil ? 1 : 0, name)
        guard let emitter = found.first else { return }
        guard let budget else { return }
        XCTAssertEqual(emitter.birthRate, 0, "\(name): a budgeted emitter rests after its burst")
        let burst = try XCTUnwrap(burstAnimation, name)
        XCTAssertLessThanOrEqual(burst.duration, budget.emitterSeconds, name)
        let cells = try XCTUnwrap(emitter.emitterCells, name)
        XCTAssertLessThanOrEqual(cells.reduce(Float(0)) { $0 + $1.birthRate * Float(budget.emitterSeconds) }, Float(budget.emitterParticles) + 0.5, name)
        for cell in cells { XCTAssertLessThanOrEqual(cell.lifetime + cell.lifetimeRange, Float(budget.emitterLifetime) + 0.001, name) }
    }

    func testAPageWithoutABudgetIsDrawnWithItsParticles() throws { try check("no budget, particles", particles: true, budget: nil) }

    func testABudgetedPageWithoutParticlesIsDrawn() throws { try check("budget, no particles", particles: false, budget: .plugin) }

    func testABudgetedPageWithParticlesIsDrawnWithinTheBudget() throws { try check("budget, particles", particles: true, budget: .plugin) }

    func testABudgetSetAfterTheFirstPictureHoldsTheParticles() throws {
        try check("budget set later, particles", particles: true, budget: .plugin, setAfterRender: true)
    }

    private func directView(particles: Bool, trust: LoomTrust, budget: LoomEffectBudget?, setBudget: Bool = true, setAfterRender: Bool = false) throws -> (LoomMacPageView, NSWindow) {
        let document = try Document(data: LoomCompiler.compile("""
        ZStack(alignment: .topLeading) {
            \(EffectBudgetPageTests.box)
            \(particles ? EffectBudgetPageTests.dust : "")
        }.frame(width: 200, height: 200)
        """, trust: trust).encoded())
        let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 200, height: 200), trust: trust, rendersInitially: false)
        if setBudget, !setAfterRender { view.effectBudget = budget }
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        if setBudget, setAfterRender {
            view.effectBudget = budget
            view.updateNow()
        }
        return (view, window)
    }

    private func directPixel(_ view: LoomMacPageView) throws -> [UInt8] {
        let image = try XCTUnwrap(view.snapshotImage(scale: 1))
        let part = try XCTUnwrap(image.cropping(to: CGRect(x: 50, y: 50, width: 1, height: 1)))
        var bytes = [UInt8](repeating: 0, count: 4)
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let context = try XCTUnwrap(CGContext(data: &bytes, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: space,
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(part, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        return bytes
    }

    func testUntrustedDirectPageDefaultsToPluginEffectBudgetAndNeverAllowsNil() throws {
        let (view, window) = try directView(particles: true, trust: .untrusted, budget: nil, setBudget: false)
        defer { window.close() }
        XCTAssertEqual(view.effectBudget, .plugin)
        view.effectBudget = nil
        XCTAssertEqual(view.effectBudget, .plugin)
        let colour = try directPixel(view)
        XCTAssertGreaterThan(colour[0], 200)
        XCTAssertLessThan(colour[1], 80)
        let found = emitters(try XCTUnwrap(view.layer))
        XCTAssertEqual(found.count, 1)
        let emitter = try XCTUnwrap(found.first)
        XCTAssertEqual(emitter.birthRate, 0)
        let burst = try XCTUnwrap(emitter.animation(forKey: LoomPageLayers.burstKey))
        XCTAssertLessThanOrEqual(burst.duration, LoomEffectBudget.plugin.emitterSeconds)
        let cells = try XCTUnwrap(emitter.emitterCells)
        XCTAssertLessThanOrEqual(cells.reduce(Float(0)) { $0 + $1.birthRate * Float(LoomEffectBudget.plugin.emitterSeconds) }, Float(LoomEffectBudget.plugin.emitterParticles) + 0.5)
        for cell in cells { XCTAssertLessThanOrEqual(cell.lifetime + cell.lifetimeRange, Float(LoomEffectBudget.plugin.emitterLifetime) + 0.001) }
    }

    func testAppDirectPageBudgetTogglesEmittersBeforeAndAfterFirstPicture() throws {
        let (free, freeWindow) = try directView(particles: true, trust: .app, budget: nil)
        defer { freeWindow.close() }
        XCTAssertNil(free.effectBudget)
        XCTAssertEqual(emitters(try XCTUnwrap(free.layer)).count, 0)

        let (late, lateWindow) = try directView(particles: true, trust: .app, budget: .plugin, setAfterRender: true)
        defer { lateWindow.close() }
        let found = emitters(try XCTUnwrap(late.layer))
        XCTAssertEqual(found.count, 1)
        XCTAssertEqual(found.first?.birthRate, 0)
    }
}

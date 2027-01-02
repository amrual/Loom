import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class BoundedEmitterTests: XCTestCase {
    private let source = """
    state shown = true
    on go() { }
    ZStack {
        if shown {
            Particles(birthRate: 2000, lifetime: 6, lifetimeRange: 4, velocity: 80, duration: 5).frame(width: 100, height: 100)
        }
    }
    """

    private func emitter(_ view: LoomMacPageView) throws -> CAEmitterLayer {
        view.updateNow()
        return try directEmitter(view)
    }

    func testABudgetedBurstLastsHalfASecondAtMost() throws {
        let (view, window) = try renderDirect(source, budget: .plugin, setBudget: true, trust: .user)
        let fx = try emitter(view)
        XCTAssertEqual(fx.birthRate, 0, "the emitter rests after its burst")
        XCTAssertEqual(try XCTUnwrap(fx.animation(forKey: LoomPageLayers.burstKey)).duration, 0.5, accuracy: 0.001)
        _ = window
    }

    func testABudgetedBurstHoldsThreeHundredParticlesAtMost() throws {
        let (view, window) = try renderDirect(source, budget: .plugin, setBudget: true, trust: .user)
        let emitted = try XCTUnwrap(emitter(view).emitterCells).reduce(Float(0)) { $0 + $1.birthRate * 0.5 }
        XCTAssertLessThanOrEqual(emitted, 300.5)
        XCTAssertGreaterThan(emitted, 200, "the limit is what cuts the burst down")
        _ = window
    }

    func testABudgetedParticleLivesTwoSecondsAtMost() throws {
        let (view, window) = try renderDirect(source, budget: .plugin, setBudget: true, trust: .user)
        for cell in try XCTUnwrap(emitter(view).emitterCells) { XCTAssertLessThanOrEqual(cell.lifetime + cell.lifetimeRange, 2.001) }
        _ = window
    }

    func testABudgetedViewGetsFourBurstsForAUserAction() throws {
        let (view, window) = try renderDirect(source, budget: .plugin, setBudget: true, trust: .user)
        func again() throws -> CAEmitterLayer {
            set(view, "shown", .bool(false))
            set(view, "shown", .bool(true))
            return try emitter(view)
        }
        XCTAssertNotNil(try emitter(view).animation(forKey: LoomPageLayers.burstKey), "the first")
        for burst in 2...4 { XCTAssertNotNil(try again().animation(forKey: LoomPageLayers.burstKey), "burst \(burst)") }
        let refused = try again()
        XCTAssertNil(refused.animation(forKey: LoomPageLayers.burstKey), "a timer can't keep an emitter going")
        XCTAssertEqual(refused.birthRate, 0)
        XCTAssertTrue(view.dispatch("go", directInput: true))
        XCTAssertNotNil(try again().animation(forKey: LoomPageLayers.burstKey), "a click or key fires the next burst")
        _ = window
    }

    func testABudgetTakenFromAnOpenPageFreesItsParticlesAtOnce() throws {
        let (view, window) = try renderDirect("Particles(image: \"star\", birthRate: 20, lifetime: 1).frame(width: 40, height: 40)", budget: .plugin, setBudget: true, trust: .app)
        XCTAssertEqual(try emitter(view).birthRate, 0)
        view.effectBudget = nil
        view.updateNow()
        let free = try emitter(view)
        XCTAssertEqual(free.birthRate, 1)
        XCTAssertNil(free.animation(forKey: LoomPageLayers.burstKey))
        _ = window
    }

    private func renderDirect(_ source: String, budget: LoomEffectBudget? = nil, setBudget: Bool = false, trust: LoomTrust = .untrusted) throws -> (LoomMacPageView, NSWindow) {
        let doc = try Document(data: LoomCompiler.compile(source, trust: trust).encoded())
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: trust, rendersInitially: false)
        if setBudget { view.effectBudget = budget }
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    private func directEmitter(_ view: LoomMacPageView) throws -> CAEmitterLayer {
        func find(_ layer: CALayer) -> [CAEmitterLayer] { ((layer as? CAEmitterLayer).map { [$0] } ?? []) + (layer.sublayers ?? []).flatMap(find) }
        let found = find(try XCTUnwrap(view.layer))
        XCTAssertEqual(found.count, 1)
        return try XCTUnwrap(found.first)
    }

    func testUntrustedDirectPageEnforcesEmitterBurstLimitsAndActionGate() throws {
        let (view, window) = try renderDirect(source)
        defer { window.close() }
        XCTAssertEqual(view.effectBudget, .plugin)
        let first = try directEmitter(view)
        XCTAssertEqual(first.birthRate, 0)
        XCTAssertEqual(try XCTUnwrap(first.animation(forKey: LoomPageLayers.burstKey)).duration, 0.5, accuracy: 0.001)
        let emitted = try XCTUnwrap(first.emitterCells).reduce(Float(0)) { $0 + $1.birthRate * 0.5 }
        XCTAssertLessThanOrEqual(emitted, 300.5)
        XCTAssertGreaterThan(emitted, 200)
        for cell in try XCTUnwrap(first.emitterCells) { XCTAssertLessThanOrEqual(cell.lifetime + cell.lifetimeRange, 2.001) }

        func again() throws -> CAEmitterLayer {
            view.session.set("shown", .bool(false))
            view.updateNow()
            view.session.set("shown", .bool(true))
            view.updateNow()
            return try directEmitter(view)
        }
        for _ in 2...4 { XCTAssertNotNil(try again().animation(forKey: LoomPageLayers.burstKey)) }
        let refused = try again()
        XCTAssertNil(refused.animation(forKey: LoomPageLayers.burstKey))
        XCTAssertEqual(refused.birthRate, 0)
        XCTAssertTrue(view.session.handle("go", directInput: true))
        XCTAssertNotNil(try again().animation(forKey: LoomPageLayers.burstKey))
    }

    func testAppDirectPageClearingBudgetFreesParticles() throws {
        let (view, window) = try renderDirect("Particles(image: \"star\", birthRate: 20, lifetime: 1).frame(width: 40, height: 40)", budget: .plugin, setBudget: true, trust: .app)
        defer { window.close() }
        XCTAssertEqual(try directEmitter(view).birthRate, 0)
        view.effectBudget = nil
        view.updateNow()
        let free = try directEmitter(view)
        XCTAssertEqual(free.birthRate, 1)
        XCTAssertNil(free.animation(forKey: LoomPageLayers.burstKey))
    }

    func testUntrustedDirectPageEnforcesPhysicsBudgetByDefault() throws {
        let items = (0..<340).map { "[id: \"b\($0)\", x: \(($0 % 20) * 10), y: \(($0 / 20) * 10)]" }.joined(separator: ",")
        let physicsSource = """
        import p2d
        state items = [\(items)]
        state inspected = nil
        on inspect(id) { inspected = p2d.body(id) }
        Physics(gravity: [0, 300], hz: 240, substeps: 8, maxBodies: 4000) {
            for item in items {
                Rect().frame(width: 4, height: 4).offset(x: item.x, y: item.y).body(.dynamic).id(item.id)
            }
        }.frame(width: 300, height: 300)
        """
        let (untrusted, untrustedWindow) = try renderDirect(physicsSource)
        defer { untrustedWindow.close() }
        XCTAssertEqual(untrusted.effectBudget, .plugin)
        untrusted.effectBudget = nil
        XCTAssertEqual(untrusted.effectBudget, .plugin)
        func hasBody(_ view: LoomMacPageView, _ id: String) -> Bool {
            XCTAssertTrue(view.handle("inspect", [.string(id)]))
            if case .record? = view.runtime.value(of: "inspected") { return true }
            return false
        }
        XCTAssertTrue(hasBody(untrusted, "b0"))
        XCTAssertFalse(hasBody(untrusted, "b320"))

        let (app, appWindow) = try renderDirect(physicsSource, budget: nil, setBudget: true, trust: .app)
        defer { appWindow.close() }
        XCTAssertNil(app.effectBudget)
        XCTAssertTrue(hasBody(app, "b320"))
    }
}

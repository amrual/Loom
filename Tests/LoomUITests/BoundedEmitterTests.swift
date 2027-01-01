import AppKit
import XCTest
import LoomApp
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class BoundedEmitterPageEvents: PageEvents {
    func ready(_ page: Page) {}
    func action(_ page: Page, name: String, arguments: [LoomApp.Value]) {}
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [LoomApp.Value]) {}
    func mediaNeeded(_ page: Page, ticket: Ticket, source: String, request: MediaRequest) {}
    func mediaReleased(_ page: Page, ticket: Ticket) {}
    func failed(_ page: Page, failure: PageFailure) {}
}

final class BoundedEmitterTests: XCTestCase {
    private var pages: [Page] = []

    override func tearDown() {
        pages.forEach { $0.close() }
        pages = []
        super.tearDown()
    }
    private let source = """
    state shown = true
    on go() { }
    ZStack {
        if shown {
            Particles(birthRate: 2000, lifetime: 6, lifetimeRange: 4, velocity: 80, duration: 5).frame(width: 100, height: 100)
        }
    }
    """

    private func render(_ source: String, budget: LoomEffectBudget?, trust: LoomTrust = .user) throws -> (LoomView, NSWindow) {
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 300), trust: trust, rendersInitially: false)
        view.effectBudget = budget
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    private func emitter(_ view: LoomView) throws -> CAEmitterLayer {
        func find(_ layer: CALayer) -> [CAEmitterLayer] { ((layer as? CAEmitterLayer).map { [$0] } ?? []) + (layer.sublayers ?? []).flatMap(find) }
        view.rustPage?.flushPendingSync()
        let found = find(try XCTUnwrap(view.layer))
        XCTAssertEqual(found.count, 1)
        return try XCTUnwrap(found.first)
    }

    func testABudgetedBurstLastsHalfASecondAtMost() throws {
        let (view, window) = try render(source, budget: .plugin)
        let fx = try emitter(view)
        XCTAssertEqual(fx.birthRate, 0, "the emitter rests after its burst")
        XCTAssertEqual(try XCTUnwrap(fx.animation(forKey: LoomPipelineHost.burstKey)).duration, 0.5, accuracy: 0.001)
        _ = window
    }

    func testABudgetedBurstHoldsThreeHundredParticlesAtMost() throws {
        let (view, window) = try render(source, budget: .plugin)
        let emitted = try XCTUnwrap(emitter(view).emitterCells).reduce(Float(0)) { $0 + $1.birthRate * 0.5 }
        XCTAssertLessThanOrEqual(emitted, 300.5)
        XCTAssertGreaterThan(emitted, 200, "the limit is what cuts the burst down")
        _ = window
    }

    func testABudgetedParticleLivesTwoSecondsAtMost() throws {
        let (view, window) = try render(source, budget: .plugin)
        for cell in try XCTUnwrap(emitter(view).emitterCells) { XCTAssertLessThanOrEqual(cell.lifetime + cell.lifetimeRange, 2.001) }
        _ = window
    }

    func testABudgetedViewGetsFourBurstsForAUserAction() throws {
        let (view, window) = try render(source, budget: .plugin)
        func again() throws -> CAEmitterLayer {
            set(view, "shown", .bool(false))
            set(view, "shown", .bool(true))
            return try emitter(view)
        }
        XCTAssertNotNil(try emitter(view).animation(forKey: LoomPipelineHost.burstKey), "the first")
        for burst in 2...4 { XCTAssertNotNil(try again().animation(forKey: LoomPipelineHost.burstKey), "burst \(burst)") }
        let refused = try again()
        XCTAssertNil(refused.animation(forKey: LoomPipelineHost.burstKey), "a timer can't keep an emitter going")
        XCTAssertEqual(refused.birthRate, 0)
        XCTAssertTrue(view.handle("go", directInput: true))
        XCTAssertNotNil(try again().animation(forKey: LoomPipelineHost.burstKey), "a click or key fires the next burst")
        _ = window
    }

    func testABudgetTakenFromAnOpenPageFreesItsParticlesAtOnce() throws {
        let (view, window) = try render("Particles(image: \"star\", birthRate: 20, lifetime: 1).frame(width: 40, height: 40)", budget: .plugin, trust: .app)
        XCTAssertEqual(try emitter(view).birthRate, 0)
        view.effectBudget = nil
        view.updateNow()
        let free = try emitter(view)
        XCTAssertEqual(free.birthRate, 1)
        XCTAssertNil(free.animation(forKey: LoomPipelineHost.burstKey))
        _ = window
    }

    private func renderDirect(_ source: String, budget: LoomEffectBudget? = nil, setBudget: Bool = false, trust: LoomTrust = .untrusted) throws -> (LoomMacPageView, NSWindow) {
        let doc = try Document(data: LoomCompiler.compile(source, trust: trust).encoded())
        let context = LoomUIContext(theme: .light, localize: { $0 })
        var built: LoomMacPageView?
        let events = BoundedEmitterPageEvents()
        let destination = Destination { page, _, values, _ in
            let view = LoomMacPageView(page: page, document: doc, context: context, values: values, frame: NSRect(x: 0, y: 0, width: 300, height: 300), images: nil, trust: trust)
            try page.attach(view.session) { _ in }
            built = view
        }
        let page = try Page("bounded-emitter-direct", destination, [:], .init(), events)
        pages.append(page)
        let view = try XCTUnwrap(built)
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
        XCTAssertEqual(try XCTUnwrap(first.animation(forKey: LoomPipelineHost.burstKey)).duration, 0.5, accuracy: 0.001)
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
        for _ in 2...4 { XCTAssertNotNil(try again().animation(forKey: LoomPipelineHost.burstKey)) }
        let refused = try again()
        XCTAssertNil(refused.animation(forKey: LoomPipelineHost.burstKey))
        XCTAssertEqual(refused.birthRate, 0)
        XCTAssertTrue(view.session.handle("go", directInput: true))
        XCTAssertNotNil(try again().animation(forKey: LoomPipelineHost.burstKey))
    }

    func testAppDirectPageClearingBudgetFreesParticles() throws {
        let (view, window) = try renderDirect("Particles(image: \"star\", birthRate: 20, lifetime: 1).frame(width: 40, height: 40)", budget: .plugin, setBudget: true, trust: .app)
        defer { window.close() }
        XCTAssertEqual(try directEmitter(view).birthRate, 0)
        view.effectBudget = nil
        view.updateNow()
        let free = try directEmitter(view)
        XCTAssertEqual(free.birthRate, 1)
        XCTAssertNil(free.animation(forKey: LoomPipelineHost.burstKey))
    }

    func testUntrustedDirectPageEnforcesPhysicsBudgetByDefault() throws {
        let items = (0..<340).map { "[id: \"b\($0)\", x: \(($0 % 20) * 10), y: \(($0 / 20) * 10)]" }.joined(separator: ",")
        let physicsSource = """
        import p2d
        state items = [\(items)]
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
            if case .record? = view.sceneCall("p2d.body", [.string(id)], false) { return true }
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

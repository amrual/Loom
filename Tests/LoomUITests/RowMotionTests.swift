import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomCoreAnimationCA
@_spi(LoomTools) @testable import LoomUI

final class RowMotionTests: XCTestCase {
    private func policy(clips: String = "false") throws -> LoomRowMotion.Policy {
        LoomRowMotion.Policy(document: try LoomCompiler.compile(Self.fixture("row-motion-policy").replacingOccurrences(of: "bits => false", with: "bits => \(clips)")))
    }

    private func makeView(_ fixture: String, state: [String: Value] = [:]) throws -> LoomMacPageView {
        let view = try openPage(Self.fixture(fixture), width: 200, height: 200, state: state, trust: .app)
        view.structuralAnimation = 0
        view.updateNow()
        return view
    }

    private func layer(_ id: String, in view: LoomMacPageView) throws -> CALayer {
        try XCTUnwrap(view.attachmentLayers(id: id).first, id)
    }

    private func change(_ state: [String: Int], in view: LoomMacPageView, _ motion: LoomRowMotion, _ plan: LoomRowMotionPlan, reshaping: Set<AnyHashable> = []) {
        motion.begin(view: view, reshaping: reshaping, rows: { self.rows(view) })
        for (name, value) in state { view.runtime.set(name, .int(value)) }
        view.updateNow()
        motion.end(plan, view: view, rows: { self.rows(view) })
    }

    private func makeList(_ rows: [Int]) throws -> LoomMacPageView {
        try makeView("row-motion-list", state: ["rows": .list(rows.map(Value.int))])
    }

    private func targets(_ view: LoomMacPageView, root: CALayer) -> [AnyHashable: LoomRowMotion.Target] {
        rows(view).compactMapValues { LoomRowMotion.drawnTarget(frame: $0.frame, layerless: $0.kind == .scroll || !$0.needsLayer, root: root, presented: false, shownBy: view.attachmentLayers(id: $0.style.id)) }
    }

    private func rows(_ view: LoomMacPageView) -> [AnyHashable: Element] {
        guard let root = view.automationElements else { return [:] }
        return Dictionary(uniqueKeysWithValues: (0 ... 5).compactMap { id in
            view.automationElement("r\(id)", in: root).map { (AnyHashable(id), $0) }
        })
    }

    func testPinnedHeaderTracksItsRowInBothDirections() throws {
        let list = try openPage("ScrollView { List(spacing: 0) { for i in range(40) key i { Rect().frame(height: 50) }.rowHeight(50) } }", width: 200, height: 200, trust: .app)
        let pins = try makeView("rust-page-row-pins")
        list.updateNow()
        pins.pinRows(to: list)
        let scroll = try XCTUnwrap(list.firstScroll())
        for (offset, y) in [(400, 100), (550, 8), (400, 100)] {
            list.scroll(scroll, toOffset: CGFloat(offset))
            let header = try layer("d1", in: pins)
            XCTAssertEqual(header.convert(header.bounds, to: pins.layer).minY, CGFloat(y), accuracy: 0.5)
        }
    }

    func testThePolicyIsReadFromTheDocument() throws {
        let policy = try policy()
        XCTAssertEqual(policy.duration, 0.3)
        XCTAssertEqual(policy.curve, .linear)
        XCTAssertEqual(policy.resizeTolerance, 0.5)
        XCTAssertEqual(policy.entryDirectives.count, 128)
        XCTAssertEqual(policy.entryDirectives[4], 1)
        XCTAssertEqual(policy.entryDirectives[32], 4)
        XCTAssertEqual(policy.entryDirectives[36], 5)
        XCTAssertEqual(policy.clippingDirectives, [Bool](repeating: false, count: 32))

        let fallback = LoomRowMotion.Policy(document: nil)
        XCTAssertEqual(fallback.duration, 0.2)
        XCTAssertEqual(fallback.curve, .easeOut)
        XCTAssertEqual(fallback.entryDirectives, [Int](repeating: 0, count: 128))
        let eased = LoomRowMotion.Policy(document: try LoomCompiler.compile("meta curve = \"easeInOut\"\nSpacer()"))
        XCTAssertEqual(eased.curve, .easeInEaseOut)
        XCTAssertEqual(eased.timing, CAMediaTimingFunction(name: .easeInEaseOut))
    }

    func testAKeyedInsertSlidesTheSurvivorsAndFadesTheNewRow() throws {
        let view = try makeList([1, 2, 3])
        let root = try XCTUnwrap(view.layer)
        let before = targets(view, root: root)
        let motion = LoomRowMotion(policy: try policy())
        motion.scheduleRestore = { _, work in work() }
        motion.begin(view: view, rows: { self.rows(view) })
        view.runtime.set("rows", .list([0, 1, 2, 3].map { .int($0) }))
        view.updateNow()
        motion.end(LoomRowMotionPlan(slides: true, fadeIn: [0]), view: view, rows: { self.rows(view) })

        let after = targets(view, root: root)
        for id in 1 ... 3 {
            let was = try XCTUnwrap(before[AnyHashable(id)])
            let now = try XCTUnwrap(after[AnyHashable(id)])
            XCTAssertEqual(now.frame.minY - was.frame.minY, 40, accuracy: 0.5)
            for layer in now.layers {
                let slide = try XCTUnwrap(layer.animation(forKey: LoomRowMotion.positionKey) as? CABasicAnimation)
                XCTAssertTrue(slide.isAdditive)
                XCTAssertEqual(abs(try XCTUnwrap((slide.fromValue as? NSValue)?.pointValue.y)), 40, accuracy: 0.5)
                XCTAssertEqual(slide.duration, 0.3)
                XCTAssertEqual(slide.timingFunction, CAMediaTimingFunction(name: .linear))
            }
        }
        let inserted = try XCTUnwrap(after[AnyHashable(0)])
        XCTAssertFalse(inserted.layers.isEmpty)
        for layer in inserted.layers {
            let fade = try XCTUnwrap(layer.animation(forKey: "opacity") as? CABasicAnimation)
            XCTAssertEqual((fade.fromValue as? NSNumber)?.floatValue, 0)
            XCTAssertEqual(fade.duration, 0.3)
            XCTAssertNil(layer.animation(forKey: LoomRowMotion.positionKey))
        }
        XCTAssertFalse(motion.isActive)
    }

    func testAHostedViewSlidesFromItsPlaceAndFadesInWithItsRow() throws {
        let view = try makeList([]), root = try XCTUnwrap(view.layer), motion = LoomRowMotion(policy: try policy())
        motion.scheduleRestore = { _, work in work() }
        let known = CALayer(), added = CALayer(), entering = CALayer()
        func row(at top: CGFloat, hosting hosted: [(layer: CALayer, left: CGFloat)]) -> LoomRowMotion.Target {
            LoomLayerTransaction.begin(animated: false)
            for (layer, left) in hosted {
                root.addSublayer(layer)
                layer.frame = CGRect(x: left, y: top, width: 40, height: 40)
            }
            LoomLayerTransaction.commit()
            return LoomRowMotion.Target(layers: [], frame: CGRect(x: 0, y: top, width: 200, height: 40), isLayerless: true, natives: hosted.map(\.layer))
        }
        motion.begin(view: view, targets: { _, _ in [1: row(at: 0, hosting: [(known, 10)])] })
        motion.end(LoomRowMotionPlan(slides: true, fadeIn: [0]), view: view, targets: { _, _ in
            [0: row(at: 0, hosting: [(entering, 10)]), 1: row(at: 40, hosting: [(known, 30), (added, 80)])]
        })

        for (layer, start) in [(known, CGPoint(x: -20, y: -40)), (added, CGPoint(x: 0, y: -40))] {
            let slide = try XCTUnwrap(layer.animation(forKey: LoomRowMotion.positionKey) as? CABasicAnimation)
            XCTAssertTrue(slide.isAdditive)
            XCTAssertEqual((slide.fromValue as? NSValue)?.pointValue, start)
            XCTAssertNil(layer.animation(forKey: LoomRowMotion.fadeKey))
        }
        let fade = try XCTUnwrap(entering.animation(forKey: LoomRowMotion.fadeKey) as? CABasicAnimation)
        XCTAssertEqual((fade.fromValue as? NSNumber)?.floatValue, 0)
        XCTAssertEqual((fade.toValue as? NSNumber)?.floatValue, 1)
        XCTAssertNil(entering.animation(forKey: LoomRowMotion.positionKey))
    }

    func testAPartThatAppearsByItselfIsNotHeldAtItsFirstOpacity() throws {
        let view = try makeList([]), root = try XCTUnwrap(view.layer), motion = LoomRowMotion(policy: try policy())
        let hidden = CALayer(), rising = CALayer()
        for (layer, opacity) in [(hidden, Float(0)), (rising, 0.3)] {
            (layer.frame, layer.opacity) = (CGRect(x: 0, y: 0, width: 40, height: 40), opacity)
            root.addSublayer(layer)
        }
        motion.begin(view: view, targets: { _, _ in [:] })
        motion.end(LoomRowMotionPlan(slides: true, fadeIn: [0]), view: view, targets: { _, _ in
            [0: LoomRowMotion.Target(layers: [], frame: CGRect(x: 0, y: 0, width: 200, height: 40), isLayerless: true, natives: [hidden, rising])]
        })
        XCTAssertNil(hidden.animation(forKey: LoomRowMotion.fadeKey))
        XCTAssertNil(try XCTUnwrap(rising.animation(forKey: LoomRowMotion.fadeKey) as? CABasicAnimation).toValue)
    }

    func testThePartsOfARowThatChangesItsHeightSlideFromWhereTheyWere() throws {
        LoomLayerPresentation.evaluatesAnimations = true
        defer { LoomLayerPresentation.evaluatesAnimations = false }
        let view = try makeView("row-motion-message"), root = try XCTUnwrap(view.layer), motion = LoomRowMotion(policy: try policy()), plan = LoomRowMotionPlan(slides: true, resizes: true)
        motion.scheduleRestore = { _, work in work() }
        func slide(_ id: String) throws -> CABasicAnimation? { try layer(id, in: view).animation(forKey: LoomRowMotion.innerKey) as? CABasicAnimation }
        func top(_ id: String, shown: Bool = true) throws -> CGFloat { try XCTUnwrap(LoomRowMotion.frame(of: try layer(id, in: view), presented: shown, in: root)).minY }
        let start = try top("time")

        change(["lines": 2], in: view, motion, plan, reshaping: [1])
        let time = try XCTUnwrap(slide("time"))
        XCTAssertTrue(time.isAdditive)
        XCTAssertEqual(time.duration, 0.3)
        XCTAssertEqual(time.timingFunction, CAMediaTimingFunction(name: .linear))
        XCTAssertEqual(try top("time"), start, accuracy: 0.5)
        XCTAssertEqual(abs(try top("time", shown: false) - start), 30, accuracy: 0.5)
        XCTAssertNotNil(try layer("mark", in: view).animation(forKey: "transform.translation.y"))
        for id in ["text", "more", "mark"] { XCTAssertNil(try slide(id), id) }

        change(["head": 10], in: view, motion, plan, reshaping: [1])
        XCTAssertEqual(try top("time"), start, accuracy: 0.5)
        XCTAssertIdentical(try slide("time"), time)
        change(["lines": 1], in: view, motion, plan, reshaping: [1])
        XCTAssertEqual(try top("time"), start, accuracy: 0.5)
        XCTAssertNil(try slide("time"))
        change(["lines": 2], in: view, motion, plan)
        XCTAssertNil(try slide("time"))
    }

    func testBlocksUnderAGrowingBlockStayWhereTheyAre() throws {
        LoomLayerPresentation.evaluatesAnimations = true
        defer { LoomLayerPresentation.evaluatesAnimations = false }
        let view = try openPage(Self.fixture("row-motion-blocks"), width: 240, height: 360, trust: .app), motion = LoomRowMotion(policy: try policy())
        view.structuralAnimation = 0
        view.updateNow()
        motion.scheduleRestore = { _, work in work() }
        let root = try XCTUnwrap(view.layer), ids = ["plain3", "quote4", "first4", "second4", "text4", "link4", "chip4", "time4", "plain5"]
        func shown(_ presented: Bool) throws -> [CGRect] { try ids.map { try XCTUnwrap(LoomRowMotion.frame(of: XCTUnwrap(view.attachmentLayers(id: $0).first, $0), presented: presented, in: root), $0) } }
        for (open, pause) in [(1, 0), (0, 0.4), (1, 0.1), (0, 0.1)] {
            Thread.sleep(forTimeInterval: pause)
            let before = try shown(true)
            change(["open": open, "upd": 1], in: view, motion, LoomRowMotionPlan(slides: true, resizes: true), reshaping: [4])
            let first = try shown(true), last = try shown(false)
            for (at, id) in ids.enumerated() {
                XCTAssertEqual(first[at].minX, last[at].minX, accuracy: 0.5, id)
                XCTAssertEqual(first[at].minY, at < 3 ? before[at].minY : last[at].minY, accuracy: 1, id)
            }
        }
    }

    func testARunningFadeAndClipOfARowGoOnInTheNextChange() throws {
        let view = try makeView("row-motion-message"), motion = LoomRowMotion(policy: try policy(clips: "true")), row = try layer("r1", in: view)
        motion.scheduleRestore = { _, work in work() }
        change(["width": 150], in: view, motion, LoomRowMotionPlan(slides: true, resizes: true))
        XCTAssertNil(row.mask)
        change(["lines": 2], in: view, motion, LoomRowMotionPlan(slides: true, resizes: true, fadeIn: [1]))
        let fade = try XCTUnwrap(row.animation(forKey: LoomRowMotion.fadeKey)), mask = try XCTUnwrap(row.mask), clip = try XCTUnwrap(mask.animation(forKey: LoomRowMotion.clipKey))
        let bounds = try XCTUnwrap((clip as? CAAnimationGroup)?.animations?.first as? CABasicAnimation)
        XCTAssertEqual([bounds.fromValue, bounds.toValue].map { ($0 as? NSValue)?.rectValue.height }, [40, 70])

        change(["head": 10], in: view, motion, LoomRowMotionPlan(slides: true))
        XCTAssertNotNil(row.animation(forKey: LoomRowMotion.positionKey))
        XCTAssertIdentical(row.animation(forKey: LoomRowMotion.fadeKey), fade)
        XCTAssertIdentical(row.mask, mask)
        XCTAssertIdentical(mask.animation(forKey: LoomRowMotion.clipKey), clip)
    }

    func testScrolledListInsertsMovesAndRemovesKeyedRows() throws {
        let prefix = Array(5 ... 14), suffix = Array(15 ... 22)
        let view = try makeList(prefix + [1, 2, 3] + suffix)
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 360)
        view.updateNow()
        let motion = LoomRowMotion(policy: try policy())
        motion.scheduleRestore = { _, work in work() }
        motion.begin(view: view, removing: [2], rows: { self.rows(view) })
        view.runtime.set("rows", .list((prefix + [0, 3, 1] + suffix).map(Value.int)))
        view.updateNow()
        motion.end(LoomRowMotionPlan(slides: true, fadeIn: [0], fadeOut: [2]), view: view, rows: { self.rows(view) })
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 360)
        XCTAssertNotNil(try layer("r0", in: view).animation(forKey: "opacity"))
        XCTAssertNotNil(try layer("r3", in: view).animation(forKey: LoomRowMotion.positionKey))
        XCTAssertNotNil(view.layer?.sublayers?.last?.animation(forKey: "opacity"))
    }

    func testARemovedRowFadesOutAsAGhost() throws {
        let view = try makeList([1, 2, 3])
        let root = try XCTUnwrap(view.layer)
        let motion = LoomRowMotion(policy: try policy())
        motion.scheduleRestore = { _, work in work() }
        let sublayers = root.sublayers?.count ?? 0
        motion.begin(view: view, removing: [2], rows: { self.rows(view) })
        view.runtime.set("rows", .list([1, 3].map { .int($0) }))
        view.updateNow()
        motion.end(LoomRowMotionPlan(slides: true, fadeOut: [2]), view: view, rows: { self.rows(view) })

        let ghost = try XCTUnwrap(root.sublayers?.last)
        XCTAssertEqual(root.sublayers?.count, sublayers + 1)
        XCTAssertNotNil(ghost.contents)
        XCTAssertEqual(ghost.zPosition, 1)
        XCTAssertEqual(ghost.opacity, 0)
        let fade = try XCTUnwrap(ghost.animation(forKey: "opacity") as? CABasicAnimation)
        XCTAssertEqual((fade.fromValue as? NSNumber)?.floatValue, 1)
        XCTAssertEqual((fade.toValue as? NSNumber)?.floatValue, 0)
        XCTAssertEqual(fade.duration, 0.3)
        fade.delegate?.animationDidStop?(fade, finished: true)
        XCTAssertNil(ghost.superlayer)
    }

    func testViewportSlidesAddAnAdditivePositionAnimation() throws {
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let document = try LoomCompiler.compile("Spacer()")
        let frame = NSRect(x: 0, y: 0, width: 100, height: 100)
        let history = openPage(document: document, context: context, frame: frame, trust: .app)
        history.slideViewport(by: 0, duration: 0.25, timing: CAMediaTimingFunction(name: .easeOut))
        XCTAssertNil(history.layer?.animationKeys())

        history.slideViewport(by: 24, duration: 0.25, timing: CAMediaTimingFunction(name: .easeOut))
        let layer = try XCTUnwrap(history.layer)
        let key = try XCTUnwrap(layer.animationKeys()?.first { $0.hasPrefix(LoomMacPageView.viewportSlidePrefix) })
        let slide = try XCTUnwrap(layer.animation(forKey: key) as? CABasicAnimation)
        XCTAssertTrue(slide.isAdditive)
        XCTAssertEqual((slide.fromValue as? NSValue)?.pointValue.y, 24)
        XCTAssertEqual(slide.duration, 0.25)
    }
}

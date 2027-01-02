#if LOOM_PORTABLE
import CLoomBridge
import LoomApp; import LoomBridge
import LoomCompiler
import LoomCore
import LoomCoreAnimation
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class DocumentModalMorphTests: HeldMotionTestCase {
    private typealias Source = TestMorphSourceView

    private final class Morph: LoomDocumentModalMorphing {
        let request: LoomDocumentModal.MorphRequest
        var isOpening: Bool { request.opening }
        var presentedOpeningFrame: CGRect? { request.opening ? CGRect(x: 1, y: 2, width: 30, height: 40) : nil }
        var retargets: [CGRect] = []
        var cancelled = 0

        init(_ request: LoomDocumentModal.MorphRequest) { self.request = request }
        func retarget(to modal: CGRect, contentSize: CGSize) { retargets.append(modal) }
        func cancel() { cancelled += 1 }
    }

    private static let chrome = """
    state modal = nil
    state requested = nil
    state line = 0
    state bw = 0
    state bh = 0
    state footer = nil
    state moves = nil
    state morphing = false
    state full = false
    state blur = false
    state dimAlpha = 0.3
    state blurShown = true
    on present(steps, layer) { moves = ["n": 1, "done": "chrome", "chrome": ["duration": 0.2, "opacity": [0, 1]]] }
    on dismiss(kind, layer) { moves = kind == "morph" ? nil : ["n": 2, "done": "chrome", "chrome": ["duration": 0.2, "opacity": [1, 0]]] }
    ZStack {
        Spacer().fillWidth().fillHeight().id("modal.dim")
        ZStack(alignment: .topLeading) {
            Spacer().frame(width: requested[0], height: requested[1]).id("modal.page")
            Media("modal:content").frame(width: requested[0], height: requested[1]).id("modal.content")
        }.background("#ffffff").border("#00000080", width: line).id("modal.container")
    }.frame(width: bw, height: bh)
    """

    private let window = LoomViewWindow(size: CGSize(width: 800, height: 600))
    private let source = Source(frame: CGRect(x: 40, y: 500, width: 80, height: 30))
    private var morphs: [Morph] = []
    private lazy var document = try! LoomCompiler.compile(Self.chrome)

    override func setUp() {
        super.setUp()
        window.root.addSubview(source)
    }

    override func tearDown() {
        LoomDocumentModal.host = .init()
        TestSheet.closeAll()
        super.tearDown()
    }

    private func recordMorphs() {
        LoomDocumentModal.host.morph = { [unowned self] in
            morphs.append(Morph($0))
            return morphs.last
        }
    }

    private func present(source: (() -> LoomHostView?)? = nil, region: (() -> LoomDocumentModal.Region?)? = nil, state: [String: Value] = [:]) -> TestSheet {
        let sheet = TestSheet(document, state: state)
        LoomModalMorphContext.withSource(source) { LoomModalMorphContext.withRegion(region) { sheet.open(in: window) } }
        return sheet
    }

    func testTwoSheetsKeepTheirSharedButtonHiddenUntilBothReleaseIt() {
        recordMorphs()
        for reverse in [false, true] {
            let first = present(source: { [source] in source })
            morphs.last?.request.completion()
            let second = present(source: { [source] in source })
            morphs.last?.request.completion()
            let (early, late) = reverse ? (second, first) : (first, second)
            early.close(["morphs": false])
            XCTAssertEqual(source.alphaValue, 0)
            late.close(["morphs": false])
            XCTAssertEqual(source.alphaValue, 1)
            pass(1)
        }
    }

    func testLandingFollowsTheSourceMovedWhileThePageHearsThatItCloses() {
        recordMorphs()
        let sheet = present(source: { [source] in source })
        sheet.heard = { [source] in if $0 == "closes" { source.frame.origin.x = 170 } }
        sheet.close()
        XCTAssertNil(window.modals.top(placed: false))
        XCTAssertEqual(morphs.last?.request.control.minX, 170)
    }

    func testAModalGrowsFromItsSourceAndReturnsToWhereItIsNow() throws {
        recordMorphs()
        source.backgroundColor = .black
        source.cornerRadius = 6
        let modal = present(source: { [source] in source })
        let opening = try XCTUnwrap(morphs.first)
        let image = try XCTUnwrap(opening.request.image)
        XCTAssertEqual(morphs.count, 1)
        XCTAssertTrue(opening.request.opening)
        XCTAssertEqual(opening.request.control, CGRect(x: 40, y: 500, width: 80, height: 30))
        XCTAssertEqual(opening.request.modal, CGRect(x: 250, y: 200, width: 300, height: 200))
        XCTAssertEqual(opening.request.controlCornerRadius, 6)
        XCTAssertEqual(source.alphaValue, 0)
        opening.request.completion()
        XCTAssertEqual(source.alphaValue, 0)
        source.isHidden = true
        source.frame.origin = CGPoint(x: 400, y: 100)
        source.cornerRadius = 12
        source.maskedCorners = [.layerMinXMinYCorner]
        modal.close()
        XCTAssertEqual(morphs.count, 2)
        XCTAssertFalse(morphs[1].request.opening)
        XCTAssertEqual(morphs[1].request.control, CGRect(x: 400, y: 100, width: 80, height: 30))
        XCTAssertEqual(morphs[1].request.controlCornerRadius, 12)
        XCTAssertEqual(morphs[1].request.controlCorners, [.layerMinXMinYCorner])
        XCTAssertTrue(morphs[1].request.image === image)
        XCTAssertFalse(modal.isClosed)
        morphs[1].request.completion()
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertTrue(modal.isClosed)
        pass(1)
        XCTAssertNil(modal.view?.window)
    }

    func testAModalGrowsFromItsRegionAndTellsItAboutTheHold() throws {
        recordMorphs()
        var holds: [Bool] = []
        let modal = present(region: { [source] in
            .init(view: source, rect: CGRect(x: 10, y: 5, width: 20, height: 12), cornerRadius: 4, onHold: { holds.append($0) })
        })
        XCTAssertEqual(morphs.first?.request.control, CGRect(x: 50, y: 505, width: 20, height: 12))
        XCTAssertEqual(morphs.first?.request.controlCornerRadius, 4)
        XCTAssertEqual(holds, [true])
        XCTAssertEqual(source.alphaValue, 1)
        modal.close()
        XCTAssertEqual(morphs.last?.request.control, CGRect(x: 50, y: 505, width: 20, height: 12))
        morphs.last?.request.completion()
        XCTAssertEqual(holds, [true, false])
    }

    func testAnEmptyRegionOnAVisibleViewDoesNotStartAMorph() {
        recordMorphs()
        let sheet = present(region: { [source] in .init(view: source, rect: .zero) })
        XCTAssertFalse(sheet.isClosing)
        XCTAssertTrue(morphs.isEmpty)
    }

    func testARegionComesBeforeASource() {
        recordMorphs()
        var asked = false
        let sheet = present(source: { [source] in
            asked = true
            return source
        }, region: { [window] in .init(view: window.root, rect: CGRect(x: 0, y: 0, width: 9, height: 9)) })
        XCTAssertEqual(morphs.map(\.request.control), [CGRect(x: 0, y: 0, width: 9, height: 9)])
        XCTAssertFalse(asked)
        withExtendedLifetime(sheet) {}
    }

    func testASourceThatIsGoneClosesTheUsualWay() {
        recordMorphs()
        let modal = present(source: { [source] in source })
        morphs.first?.request.completion()
        source.removeFromSuperview()
        modal.close()
        XCTAssertEqual(morphs.count, 1)
        XCTAssertEqual(source.alphaValue, 1)
        pass(1)
        XCTAssertTrue(modal.isClosed)
        XCTAssertNil(modal.view?.window)
    }

    func testALiveRegionLandsItsOwnLayer() throws {
        recordMorphs()
        let layer = SimpleLayer()
        source.backgroundColor = .black
        let modal = present(region: { [source] in
            .init(view: source, rect: source.bounds, cornerRadius: 4, onHold: { _ in }, landingLayer: {
                source.frame.origin = CGPoint(x: 120, y: 80)
                return layer
            })
        })
        XCTAssertNotNil(morphs.first?.request.image)
        modal.close()
        XCTAssertEqual(morphs.count, 2)
        let closing = morphs[1].request
        let landing = try XCTUnwrap(closing.liveControl)
        XCTAssertTrue(landing.layer === layer)
        XCTAssertTrue(landing.host === source)
        XCTAssertEqual(closing.control, CGRect(x: 120, y: 80, width: 80, height: 30))
        XCTAssertEqual(closing.controlCornerRadius, 4)
        XCTAssertEqual(closing.controlCorners, .all)
        XCTAssertNil(closing.image)
        XCTAssertEqual(closing.startingFrame, morphs[0].presentedOpeningFrame)
        XCTAssertEqual(morphs[0].cancelled, 1)
    }

    func testAHeldRegionWithoutALayerDoesNotStartAClosingMorph() {
        checkRejectedLanding(undersized: false)
    }

    func testATinyContainerDoesNotAskForALandingLayer() {
        checkRejectedLanding(undersized: true)
    }

    private func checkRejectedLanding(undersized: Bool) {
        recordMorphs()
        var calls = 0
        var holds: [Bool] = []
        let modal = present(region: { [source] in
            .init(view: source, rect: source.bounds, onHold: { holds.append($0) }, landingLayer: {
                calls += 1
                return undersized ? SimpleLayer() : nil
            })
        })
        XCTAssertEqual(holds, [true])
        if undersized { modal.box.frame.size.width = 0.99 }
        modal.close()
        XCTAssertEqual(calls, undersized ? 0 : 1)
        XCTAssertEqual(morphs.map(\.isOpening), [true])
        XCTAssertEqual(holds, [true, false])
    }

    func testAModalWhoseMotionDoesNotStartIsThereAndItsSourceStays() {
        LoomDocumentModal.host.morph = { $0.completion(); return nil }
        let modal = present(source: { [source] in source })
        XCTAssertFalse(modal.sheet.frame.isMorphing)
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertEqual(modal.content.convert(modal.content.bounds, to: nil), CGRect(x: 250, y: 200, width: 300, height: 200))
        modal.close()
        pass(1)
        XCTAssertTrue(modal.isClosed)
        XCTAssertNil(modal.view?.window)
        var holds: [Bool] = []
        let unheld = present(region: { [source] in
            .init(view: source, rect: source.bounds, onHold: { holds.append($0) }, landingLayer: {
                XCTFail("An unheld region must not supply a layer")
                return nil
            })
        })
        unheld.close()
        XCTAssertTrue(holds.isEmpty)
    }

    func testMenuSnapshotMorphsTheNextModalOnce() throws {
        defer { LoomModalMorphContext.clear() }
        let shot = try XCTUnwrap(LoomPixelImage.bgra(width: 4, height: 4, bytesPerRow: 16, pixels: [UInt8](repeating: 255, count: 64), space: LoomRasterSpace.sRGB))
        LoomModalMorphContext.register(image: shot, screenRect: CGRect(x: 10, y: 15, width: 40, height: 20))
        let first = TestSheet(document, ["animated": false])
        first.open(in: window)
        first.close()
        pass(0.1)
        let second = present()
        XCTAssertEqual(bubble(of: second)?.frame, CGRect(x: 10, y: 15, width: 40, height: 20))
        XCTAssertNil(LoomModalMorphContext.consumeSnapshot())
        let owner = LoomPresentationHost(frame: CGRect(x: 30, y: 40, width: 70, height: 28))
        window.root.addSubview(owner)
        LoomModalMorphContext.registerOwner(owner)
        XCTAssertTrue(LoomModalMorphContext.consumeOwner() === owner)
        XCTAssertNil(LoomModalMorphContext.consumeOwner())
        LoomModalMorphContext.registerOwner(owner)
        LoomModalMorphContext.registerOwner(source)
        XCTAssertNil(LoomModalMorphContext.consumeOwner())
        LoomModalMorphContext.registerOwner(owner)
        LoomModalMorphContext.clearOwner(owner)
        XCTAssertNil(LoomModalMorphContext.consumeOwner())
    }

    func testAMotionThatCannotStartEndsAtOnce() throws {
        recordMorphs()
        let modal = present(source: { [source] in source })
        morphs.first?.request.completion()
        modal.close()
        XCTAssertFalse(modal.isClosed)
        let previous = LoomModalMorph.reduceMotion
        defer { LoomModalMorph.reduceMotion = previous }
        LoomModalMorph.reduceMotion = { true }
        XCTAssertNil(LoomDocumentModal.engineMorph(try XCTUnwrap(morphs.last).request))
        XCTAssertNil(bubble(of: modal))
        XCTAssertTrue(modal.isClosed)
        XCTAssertEqual(source.alphaValue, 1)
    }

    func testACancelledMotionStopsAndPutsEverythingBack() throws {
        recordMorphs()
        let layer = SimpleLayer()
        layer.position = CGPoint(x: 25, y: 25)
        let modal = present(region: { [window] in
            .init(view: window.root, rect: CGRect(x: 10, y: 20, width: 50, height: 50), onHold: { _ in }, landingLayer: { layer })
        })
        morphs[0].request.completion()
        pass(0)
        pass(1)
        modal.close()
        let motion = try XCTUnwrap(LoomModalBubble(XCTUnwrap(morphs.last).request))
        pass(0)
        pass(0.1)
        XCTAssertNotEqual(layer.position, CGPoint(x: 25, y: 25))
        XCTAssertTrue(LoomHostMotion.isRunning)
        motion.cancel()
        XCTAssertFalse(LoomHostMotion.isRunning)
        XCTAssertEqual(layer.position, CGPoint(x: 25, y: 25))
        XCTAssertTrue(modal.box.superview === modal.view)
        XCTAssertEqual(modal.box.frame, place)
    }

    private func bubble(of modal: TestSheet) -> LoomNativeContainerView? { modal.sheet?.frame.box.superview?.superview as? LoomNativeContainerView }

    private func boxes(of modal: TestSheet) -> [LoomView] { modal.view.subviews.compactMap { $0 as? LoomView } }

    private func picture(of modal: TestSheet) -> SimpleLayer? {
        bubble(of: modal)?.subviews.compactMap { ($0 as? LoomLayerView)?.hosted }.first { $0.contents != nil }
    }

    private func shownContent(_ sheet: TestSheet) -> CGRect {
        var frame = sheet.content.bounds
        for view in sequence(first: sheet.content as LoomHostView, next: \.superview) {
            let shown = view.shownFrame, scale = view.shownScale
            frame = CGRect(x: shown.minX + frame.minX * scale.width, y: shown.minY + frame.minY * scale.height, width: frame.width * scale.width, height: frame.height * scale.height)
        }
        return frame
    }

    private struct SharedMotion {
        let player: LoomBridgeObject, duration: Double

        func sample(at fraction: Double) -> ModalMorphFrame { player.use { loom_modal_advance($0, duration * fraction, 0).frame } }
    }

    private func motion(opening: Bool, control: CGRect, modal: CGRect) -> SharedMotion {
        let style = ModalMorphStyle(cornerRadius: 0, controlCornerRadius: 0, controlCorners: 0, borderWidth: 0, backgroundAlpha: 1, hasControl: false)
        var frame = ModalMorphFrame()
        let start = loom_modal_player(style, .init(control), .init(modal), opening, .init(modal), false, .init(width: modal.width, height: modal.height), .init(), .init(), false, true, 1, &frame, 1)
        return SharedMotion(player: try! LoomBridgeObject(start.answer), duration: start.track.duration)
    }

    private let control = CGRect(x: 40, y: 500, width: 80, height: 30)
    private let place = CGRect(x: 250, y: 200, width: 300, height: 200)

    func testAModalMovesFromItsControlToItsPlaceByTheSharedMotion() throws {
        let modal = present(source: { [source] in source }), bubble = try XCTUnwrap(bubble(of: modal)), motion = motion(opening: true, control: control, modal: place)
        XCTAssertEqual(bubble.frame, control)
        XCTAssertEqual(source.alphaValue, 0)
        XCTAssertTrue(window.focusTarget === modal.content)
        pass(0)
        for step in 1 ..< 8 {
            pass(motion.duration / 8)
            let frame = motion.sample(at: Double(step) / 8).rect
            XCTAssertEqual(bubble.frame.minX, frame.minX, accuracy: 0.01)
            XCTAssertEqual(bubble.frame.maxY, frame.maxY, accuracy: 0.01)
            let shown = shownContent(modal), both = shown.union(bubble.frame)
            XCTAssertEqual(both.width, shown.width, accuracy: 0.02, "the content fills the bubble")
            XCTAssertEqual(both.height, shown.height, accuracy: 0.02, "the content fills the bubble")
        }
        pass(motion.duration / 4)
        XCTAssertNil(bubble.superview)
        XCTAssertTrue(boxes(of: modal).isEmpty)
        XCTAssertTrue(modal.box.superview === modal.view)
        XCTAssertEqual(modal.box.frame, place)
        XCTAssertEqual(shownContent(modal), place)
        XCTAssertTrue(window.focusTarget === modal.content)
        XCTAssertEqual(modal.content.windowMoves, 1, "the content never leaves the window")
        XCTAssertFalse(modal.sheet.frame.isMorphing)
        XCTAssertEqual(modal.view.value(of: "morphing"), .bool(false))
        XCTAssertEqual(source.alphaValue, 0)
    }

    func testAModalReturnsToWhereItsControlIsNow() throws {
        let modal = present(source: { [source] in source })
        pass(0)
        pass(2)
        source.frame.origin = CGPoint(x: 400, y: 100)
        modal.close()
        let bubble = try XCTUnwrap(bubble(of: modal)), target = CGRect(x: 400, y: 100, width: 80, height: 30)
        XCTAssertEqual(bubble.frame, place)
        pass(0)
        pass(motion(opening: false, control: target, modal: place).duration / 2)
        XCTAssertLessThan(bubble.frame.width, 200)
        XCTAssertEqual(source.alphaValue, 0)
        pass(2)
        XCTAssertEqual(bubble.frame, target)
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertTrue(modal.isClosed)
        pass(1)
        XCTAssertNil(modal.view?.window)
        XCTAssertNil(modal.content.window)
    }

    func testAModalClosedHalfwayGoesBackAndLeavesNothingBehind() throws {
        let modal = present(source: { [source] in source })
        pass(0)
        pass(0.05)
        modal.close()
        XCTAssertEqual(boxes(of: modal).count, 1)
        XCTAssertEqual(source.alphaValue, 0)
        XCTAssertNotNil(bubble(of: modal))
        pass(0)
        pass(2)
        XCTAssertEqual(source.alphaValue, 1)
        XCTAssertTrue(modal.isClosed)
        pass(1)
        XCTAssertNil(modal.view?.window)
        XCTAssertFalse(LoomHostMotion.isRunning)
    }

    func testAModalResizedWhileItOpensGoesOnFromWhereItIs() throws {
        let modal = present(source: { [source] in source }), bubble = try XCTUnwrap(bubble(of: modal))
        pass(0)
        pass(0.08)
        let shown = bubble.frame
        modal.set(["requested": [400, 320]])
        XCTAssertEqual(bubble.frame.midX, shown.midX, accuracy: 0.01)
        XCTAssertEqual(bubble.frame.width, shown.width, accuracy: 0.01)
        XCTAssertEqual(modal.box.frame.size, CGSize(width: 400, height: 320))
        XCTAssertEqual(modal.box.superview?.frame.size, CGSize(width: 400, height: 320))
        pass(0)
        XCTAssertEqual(bubble.frame.width, shown.width, accuracy: 0.01)
        pass(2)
        XCTAssertNil(bubble.superview)
        XCTAssertEqual(shownContent(modal), CGRect(x: 200, y: 140, width: 400, height: 320))
    }

    func testEveryEntranceGivesThePageItsOwnSteps() throws {
        let from = CGRect(x: 4, y: 6, width: 60, height: 90)
        let entrances: [(Value, [String])] = [
            (.null, ["opacity", "position"]), ("bottom", ["opacity", "position"]), ("scale", ["opacity", "spring"]),
            ("rect", ["opacity", "position", "scaleX", "scaleY"]), ("none", ["opacity"]), ("alpha", []), ("background", [])
        ]
        let chrome = Self.chrome.replacingOccurrences(of: "state full = false", with: "state full = false\nstate shown = nil")
            .replacingOccurrences(of: "on present(steps, layer) { ", with: "on present(steps, layer) {\nshown = steps\n")
        for (motion, expected) in entrances {
            let modal = TestSheet(try LoomCompiler.compile(chrome), ["motion": motion, "from": LoomDocumentModal.rectValue(from)])
            modal.open(in: window)
            let steps = try XCTUnwrap(modal.view.value(of: "shown")?.asList).compactMap { if case let .record(step) = $0 { step } else { nil } }
            XCTAssertEqual(steps.map { $0["property"] }, expected.map(Value.string))
            if motion == "rect" { XCTAssertEqual(steps[1].frame("source"), from) }
        }
    }

    func testAModalWhoseControlWentAwayFades() throws {
        let modal = present(source: { [source] in source })
        pass(0)
        pass(0.05)
        source.removeFromSuperview()
        modal.close()
        XCTAssertEqual(source.alphaValue, 1)
        pass(1)
        XCTAssertTrue(modal.isClosed)
        XCTAssertNil(modal.view?.window)
        pass(1)
        XCTAssertFalse(LoomHostMotion.isRunning)
    }

    func testAModalWhoseControlWentAwayReturnsToItsLastPictureAndPlace() throws {
        source.backgroundColor = .black
        source.cornerRadius = 9
        source.maskedCorners = [.layerMinXMinYCorner]
        let modal = present(source: { [source] in source })
        pass(0)
        pass(2)
        source.removeFromSuperview()
        let morph = LoomDocumentModal.host.morph
        var closing: LoomDocumentModal.MorphRequest?
        LoomDocumentModal.host.morph = { request in
            closing = request
            return morph(request)
        }
        modal.close()
        XCTAssertEqual(closing?.controlCornerRadius, 9)
        XCTAssertEqual(closing?.controlCorners, [.layerMinXMinYCorner])
        let bubble = try XCTUnwrap(bubble(of: modal)), picture = try XCTUnwrap(picture(of: modal))
        pass(0)
        pass(2)
        XCTAssertEqual(bubble.frame, control)
        XCTAssertEqual(picture.opacity, 1)
        XCTAssertTrue(modal.isClosed)
    }

    func testAModalDoesNotMoveWithReducedMotion() {
        let previous = LoomModalMorph.reduceMotion
        defer { LoomModalMorph.reduceMotion = previous }
        LoomModalMorph.reduceMotion = { true }
        let modal = present(source: { [source] in source })
        XCTAssertNil(bubble(of: modal))
        XCTAssertEqual(shownContent(modal), place)
        XCTAssertEqual(source.alphaValue, 1)
        modal.close()
        XCTAssertNil(bubble(of: modal))
        pass(1)
        XCTAssertTrue(modal.isClosed)
    }

    func testThePageBehindAMovingModalStaysVisible() throws {
        func page() -> [UInt8]? {
            window.root.picture(in: CGRect(x: 700, y: 50, width: 4, height: 4))?.bgraPixels(space: LoomRasterSpace.sRGB).map { Array($0.pixels.prefix(4)) }
        }
        window.root.backgroundColor = LoomColor(red: 0, green: 1, blue: 0, alpha: 1)
        XCTAssertEqual(page(), [0, 255, 0, 255])
        let modal = present(source: { [source] in source }, state: ["line": 2])
        XCTAssertEqual(page(), [0, 255, 0, 255])
        pass(0)
        pass(2)
        modal.close()
        pass(0)
        pass(0.1)
        XCTAssertNotNil(bubble(of: modal))
        XCTAssertEqual(page(), [0, 255, 0, 255])
    }

    func testAClickReachesTheContentWhileItMoves() throws {
        let modal = present(source: { [source] in source })
        pass(0)
        pass(0.2)
        let frame = try XCTUnwrap(bubble(of: modal)).frame
        XCTAssertTrue(window.root.hitTest(CGPoint(x: frame.midX, y: frame.midY)) === modal.content)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 5, y: 5)) === modal.view)
    }

    func testThePictureOfTheControlFadesIntoTheContent() throws {
        source.backgroundColor = .black
        let modal = present(source: { [source] in source }), picture = try XCTUnwrap(picture(of: modal))
        XCTAssertEqual(picture.frame, CGRect(origin: .zero, size: control.size))
        XCTAssertEqual([picture.opacity, Float(modal.box.superview?.alphaValue ?? 1)], [1, 0])
        pass(0)
        pass(2)
        modal.close()
        let landing = try XCTUnwrap(self.picture(of: modal))
        XCTAssertEqual(landing.opacity, 0)
        pass(0)
        pass(2)
        XCTAssertEqual(landing.opacity, 1)
    }

    func testAControlThatMayNotBeCapturedOpensTheModalWithoutAPicture() throws {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 80, height: 30)), view = LoomLayerView(layer)
        layer.contents = LoomPixelImage.bgra(width: 1, height: 1, bytesPerRow: 4, pixels: [0, 0, 255, 255], space: LoomRasterSpace.sRGB)
        window.root.addSubview(view)
        XCTAssertNotNil(LoomModalMorph.controlImage(view))
        layer.isHeldFromCapture = true
        XCTAssertNil(LoomModalMorph.controlImage(view))
        layer.isHeldFromCapture = false
        window.root.preventsCapture = true
        XCTAssertNil(LoomModalMorph.controlImage(view))
        window.root.preventsCapture = false
        view.preventsCapture = true
        let modal = present(source: { view })
        XCTAssertNotNil(bubble(of: modal))
        XCTAssertNil(picture(of: modal))
        XCTAssertEqual(modal.box.superview?.alphaValue, 1)
        XCTAssertEqual(view.alphaValue, 0)
    }

    func testARegionGivesItsPictureAndItsCorners() throws {
        source.backgroundColor = .black
        window.backingScaleFactor = 2
        let modal = present(region: { [source] in .init(view: source, rect: CGRect(x: 10, y: 5, width: 20, height: 12), cornerRadius: 4) })
        let layer = try XCTUnwrap(picture(of: modal)), image = try XCTUnwrap(layer.picture)
        XCTAssertEqual([layer.cornerRadius, layer.masksToBounds ? 1 : 0], [4, 1])
        XCTAssertEqual([image.width, image.height], [40, 24])
        XCTAssertEqual(try XCTUnwrap(bubble(of: modal)).frame, CGRect(x: 50, y: 505, width: 20, height: 12))
        XCTAssertEqual(bubble(of: modal)?.cornerRadius, 4)
    }

    func testASheetGrowsWithTheCornersOfItsBox() throws {
        recordMorphs()
        for rounding in ["cornerRadius(14)", "cornerRadius(14, curve: \"continuous\")"] {
            document = try LoomCompiler.compile(Self.chrome.replacingOccurrences(of: ".id(\"modal.container\")", with: ".\(rounding).id(\"modal.container\")"))
            _ = present(region: { [source] in .init(view: source, rect: source.bounds, cornerRadius: 4) })
            let request = try XCTUnwrap(morphs.last?.request)
            XCTAssertEqual([request.controlCornerRadius, request.cornerRadius], [4, 14], rounding)
        }
        XCTAssertEqual(morphs.count, 2)
    }

    func testAControlOfAModalOpenedAgainWhileItClosesComesBack() throws {
        let first = present(source: { [source] in source })
        pass(0)
        pass(2)
        first.close()
        pass(0)
        pass(0.05)
        let second = present(source: { [source] in source })
        pass(0)
        pass(2)
        XCTAssertEqual(source.alphaValue, 0)
        second.close()
        pass(0)
        pass(2)
        XCTAssertEqual(source.alphaValue, 1)
    }

    func testAClosedModalIsFreed() throws {
        for part in [0, 0.05, 2] {
            weak var root: LoomView?, moving: LoomHostView?
            try autoreleasepool {
                let modal = present(source: { [source] in source })
                root = modal.view
                moving = bubble(of: modal)
                XCTAssertNotNil(moving)
                pass(0)
                pass(part)
                modal.close()
                pass(0)
                pass(2)
                pass(1)
            }
            XCTAssertNil(root)
            XCTAssertNil(moving)
        }
    }

    func testTheShadowGrowsWithTheBubbleAndTheBorderLiesOverIt() throws {
        source.cornerRadius = 8
        source.maskedCorners = [.layerMinXMinYCorner]
        let modal = present(source: { [source] in source }, state: ["line": 2]), bubble = try XCTUnwrap(bubble(of: modal)), layers = modal.view.subviews.suffix(3)
        XCTAssertTrue(layers.dropFirst().first === bubble)
        XCTAssertEqual(boxes(of: modal).count, 2)
        XCTAssertEqual(bubble.backgroundColor, .loomSRGB(red: 1, green: 1, blue: 1, alpha: 1))
        XCTAssertTrue(bubble.masksToBounds)
        func look(_ index: Int, _ key: String) -> Value? {
            guard case let .record(fields)? = boxes(of: modal)[index].runtime.value(of: "look") else { return nil }
            return fields[key]
        }
        XCTAssertEqual(look(0, "corners"), .list([.double(8), .double(0), .double(0), .double(0)]))
        XCTAssertEqual(bubble.maskedCorners, [.layerMinXMinYCorner])
        XCTAssertEqual([look(0, "shadow"), look(1, "line")], [.double(0), .double(0)])
        pass(0)
        pass(motion(opening: true, control: control, modal: place).duration / 2)
        XCTAssertGreaterThan(try XCTUnwrap(look(0, "shadow")?.asDouble), 0.2)
        XCTAssertGreaterThan(try XCTUnwrap(look(0, "blur")?.asDouble), 0)
        XCTAssertEqual(try XCTUnwrap(look(1, "line")?.asDouble), 2, accuracy: 0.01)
        XCTAssertEqual(look(0, "line"), .double(0))
        XCTAssertEqual(look(1, "shadow"), .double(0))
        XCTAssertEqual(look(0, "rect"), LoomDocumentModal.rectValue(bubble.frame))
        XCTAssertEqual(bubble.maskedCorners, .all)
        window.frame = CGRect(x: 0, y: 0, width: 900, height: 700)
        XCTAssertEqual(boxes(of: modal).map(\.frame.size), [CGSize(width: 900, height: 700), CGSize(width: 900, height: 700)])
    }

    func testStackedModalsPassTheDimAndTheBlurOn() throws {
        let hands = "state blurShown = true\nstate hands = []\non handOver(visible, other, seconds) { hands = hands + [[visible, other, seconds]] }"
        func open(blurs: Bool = false) throws -> TestSheet {
            let chrome = Self.chrome.replacingOccurrences(of: "state blurShown = true", with: hands).replacingOccurrences(of: "state blur = false", with: "state blur = \(blurs)")
            let modal = TestSheet(try LoomCompiler.compile(chrome), ["animated": false])
            modal.open(in: window)
            return modal
        }
        let dimmed = try open(), lower = try open(blurs: true), upper = try open(blurs: true), top = try open()
        XCTAssertEqual([lower, upper].map { $0.view.value(of: "blurShown") }, [false, true])
        XCTAssertEqual(dimmed.view.value(of: "hands"), .list([.list([false, 0.3, 0])]))
        let gone = try XCTUnwrap(upper.view)
        upper.close()
        XCTAssertEqual(lower.view.value(of: "blurShown"), true)
        top.close(["animated": true])
        XCTAssertEqual(dimmed.view.value(of: "hands"), .list([.list([false, 0.3, 0]), .list([true, 0.3, 0.25])]))
        XCTAssertEqual(gone.value(of: "hands"), .list([]))
    }

    func testAModalLandsOnTheLiveLayerOfItsRegion() throws {
        let layer = SimpleLayer(), place = CGRect(x: 10, y: 20, width: 50, height: 50)
        let list = LoomHostView(frame: window.root.bounds)
        window.root.addSubview(list)
        list.viewport = place
        layer.position = CGPoint(x: 25, y: 25)
        var holds: [Bool] = []
        let modal = present(region: { .init(view: list, rect: place, onHold: { holds.append($0) }, landingLayer: { layer }) })
        pass(0)
        pass(2)
        layer.isHidden = true
        modal.close()
        XCTAssertFalse(layer.isHidden)
        XCTAssertEqual(layer.position, CGPoint(x: 25 + 400 - 35, y: 25 + 300 - 45))
        let bubble = try XCTUnwrap(bubble(of: modal))
        pass(0)
        for _ in 0 ..< 200 where layer.position.x > 40 {
            XCTAssertEqual(bubble.backgroundColor.alpha, 1, "the bubble covers a control that is scrolled out of sight")
            pass(0.01)
        }
        pass(2)
        XCTAssertEqual(layer.position, CGPoint(x: 25, y: 25))
        XCTAssertTrue(modal.isClosed)
        XCTAssertNil(modal.view?.window)
        XCTAssertEqual(holds, [true, false])
    }
}
#endif

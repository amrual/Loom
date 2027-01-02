import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class DiscShape: LoomHostedHitShape {
    let layer = CALayer()
    var center = CGPoint(x: 40, y: 40)
    func update(_ element: Element, size: CGSize, scale: CGFloat, space: CGColorSpace, theme: LoomTheme) {}
    func takesPointer(at point: CGPoint) -> Bool { hypot(point.x - center.x, point.y - center.y) < 15 }
}

final class AboveNativesInScrollTests: LoomUITestCase {
    static let behaviors = [
        "1. Without LoomMacPageView.aboveNativesInScrolls, aboveNatives inside a ScrollView is ignored (unchanged default)",
        "2. With it, on a natively scrolled page (an embedded page), an aboveNatives subtree inside a vertical ScrollView draws in a raised view inside the scroll's native container, above the scroll's hosted views",
        "3. The raised subtree keeps its place in the content: it scrolls with the rows and its frame in the view follows the offset",
        "4. The raised button takes its clicks over the native; the native keeps clicks outside the button's painted shape",
        "5. A native added to the scroll later stays under the raised view",
        "6. Removing the subtree removes the raised view; turning the switch off moves the layers back into the content",
        "7. Lists, horizontal scrolls and nested scrolls still ignore the modifier; aboveNatives(inScroll: true) in a top-level horizontal scroll raises into the view's plane",
        "8. Works with a host-framed Media and pass-through together (the profile head inside a page)",
        "9. On a page shorter than its viewport the raised subtree is cut by the viewport, not by the content, so it stays whole while the content shrinks around it",
    ]

    private var boxes: [String: NSView] = [:]

    override func tearDown() {
        boxes = [:]
        super.tearDown()
    }

    private func makeView(_ source: String, inScrolls: Bool = true, framed: FramedBox? = nil, configure: (LoomMacPageView) -> Void = { _ in }) throws -> (LoomMacPageView, FlippedContainer) {
        let size = NSSize(width: 300, height: 400)
        let container = FlippedContainer(frame: NSRect(origin: .zero, size: size))
        let view = openPage(document: try Document(data: LoomCompiler.compile(source).encoded()), frame: container.bounds, trust: .app)
        view.aboveNativesInScrolls = inScrolls
        configure(view)
        view.media = { [weak self] e, _ in
            if e.style.image == "avatar", let framed { return framed }
            let box = EmptyControl()
            box.view.wantsLayer = true
            box.view.layer?.backgroundColor = CGColor(red: 0, green: 0, blue: 1, alpha: 1)
            self?.boxes[e.style.image] = box.view
            return box
        }
        container.addSubview(view)
        keepWindow(container, style: [.titled])
        view.updateNow()
        CATransaction.flush()
        return (view, container)
    }

    private func hit(_ view: NSView, _ p: CGPoint) -> NSView? {
        view.hitTest(view.convert(p, to: view.superview))
    }

    private func isBlack(_ view: LoomMacPageView, _ x: Int, _ y: Int) throws -> Bool {
        let pixels = try picture(of: XCTUnwrap(view.layer), view.bounds, scale: 1, bytesPerRow: 1200), at = y * 1200 + x * 4
        return pixels[at..<(at + 3)].allSatisfy { $0 < 40 } && pixels[at + 3] > 200
    }

    private func layer(_ view: LoomMacPageView, _ id: String) throws -> CALayer {
        try XCTUnwrap(view.element(id: id)?.renderObject as? CALayer)
    }

    private static let page = """
    state taps = 0
    state shown = true
    state extra = false
    ScrollView {
        VStack(spacing: 0) {
            ZStack(alignment: .topLeading) {
                Media("avatar").frame(width: 100, height: 100).margin(leading: 20, top: 10)
                if shown {
                    Rect().frame(width: 40, height: 24).background("#000000").cornerRadius(12)
                        .margin(leading: 50, top: 80).onTap { taps += 1 }.aboveNatives().id("edit")
                }
            }.frame(width: 300, height: 140)
            if extra { Media("late").frame(width: 300, height: 100).offset(y: -100) }
            Rect().frame(width: 300, height: 800).background("#eeeeee")
        }
    }.id("scroll")
    """

    func testTheSubtreeDrawsAboveTheScrollsNatives() throws {
        let (view, _) = try makeView(Self.page)
        XCTAssertTrue(try isBlack(view, 70, 92), Self.behaviors[1])
        XCTAssertFalse(try isBlack(view, 30, 20), Self.behaviors[1])
        XCTAssertTrue(hit(view, CGPoint(x: 70, y: 92)) === view, Self.behaviors[3])
        XCTAssertTrue(hit(view, CGPoint(x: 30, y: 20)) === boxes["avatar"], Self.behaviors[3])
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "edit"))), CGRect(x: 50, y: 80, width: 40, height: 24), Self.behaviors[2])
    }

    func testAShortPageCutsTheRaisedSubtreeAtTheViewport() throws {
        let (view, _) = try makeView("""
        VStack(spacing: 0) {
            ScrollView {
                ZStack(alignment: .topLeading) {
                    Media("avatar").frame(width: 100, height: 100)
                    Rect().frame(width: 40, height: 100).background("#000000").offset(x: 50, y: 60).aboveNatives()
                }.frame(width: 300, height: 100)
            }.frame(width: 300, height: 140)
            Spacer()
        }
        """)
        let top = Int(try view.rect(of: XCTUnwrap(view.firstScroll())).minY)
        for y in [80, 120, 138] { XCTAssertTrue(try isBlack(view, 70, top + y), "\(y) \(Self.behaviors[8])") }
        for y in [142, 155] { XCTAssertFalse(try isBlack(view, 70, top + y), "\(y) \(Self.behaviors[8])") }
        XCTAssertTrue(hit(view, CGPoint(x: 70, y: top + 80)) === view, Self.behaviors[8])
        XCTAssertTrue(hit(view, CGPoint(x: 30, y: top + 80)) === boxes["avatar"], Self.behaviors[8])
    }

    func testTheButtonTakesItsClickAndTheNativeKeepsTheRest() throws {
        let (view, _) = try makeView(Self.page)
        let avatar = try XCTUnwrap(boxes["avatar"])
        XCTAssertTrue(hit(view, CGPoint(x: 70, y: 92)) === view, Self.behaviors[3])
        XCTAssertTrue(hit(view, CGPoint(x: 30, y: 20)) === avatar, Self.behaviors[3])
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 70, y: 92)))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 70, y: 92)))
        XCTAssertEqual(view.runtime.value(of: "taps")?.asInt, 1, Self.behaviors[3])
    }

    func testARaisedHostedShapeTakesOnlyItsPointsAndPressesAndDragsThere() throws {
        let inScroll = DiscShape()
        let page = DiscShape()
        page.center = CGPoint(x: 200, y: 300)
        let source = try Self.fixture("overlay-raised-shape-events")
        let (view, _) = try makeView(source) { view in
            view.hostedLayers = { e in e.style.image == "disc" ? inScroll : e.style.image == "page" ? page : nil }
        }
        let avatar = try XCTUnwrap(boxes["avatar"])
        let below = try XCTUnwrap(boxes["below"])
        XCTAssertTrue(hit(view, CGPoint(x: 40, y: 40)) === view)
        XCTAssertTrue(hit(view, CGPoint(x: 80, y: 80)) === avatar)
        XCTAssertTrue(hit(view, CGPoint(x: 200, y: 300)) === view)
        XCTAssertTrue(hit(view, CGPoint(x: 150, y: 300)) === below)
        inScroll.center = CGPoint(x: 80, y: 80)
        XCTAssertTrue(hit(view, CGPoint(x: 80, y: 80)) === view)
        XCTAssertTrue(hit(view, CGPoint(x: 40, y: 40)) === avatar)
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 80, y: 80)))
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 81, y: 80)))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 81, y: 80)))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "presses")?.asList?.count, 2)
        XCTAssertEqual(view.runtime.value(of: "dragged")?.asList?.first?.asList?.compactMap(\.asDouble), [81, 80])
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 200, y: 300)))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 200, y: 300)))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "presses")?.asList?.count, 4)
        XCTAssertEqual(view.runtime.value(of: "presses")?.asList?.last, .list([.string("page"), .bool(false)]))
    }

    func testTheRaisedSubtreeScrollsWithTheRows() throws {
        let (view, _) = try makeView(Self.page)
        let scroll = try XCTUnwrap(view.element(id: "scroll"))
        view.scroll(scroll, toOffset: 50, animated: false)
        view.updateNow()
        CATransaction.flush()
        XCTAssertEqual(scroll.scrollOffset.y, 50)
        let edit = try XCTUnwrap(view.element(id: "edit"))
        XCTAssertEqual(view.rect(of: edit).minY, 30, accuracy: 0.5, Self.behaviors[2])
        XCTAssertTrue(hit(view, CGPoint(x: 70, y: 42)) === view, Self.behaviors[3])
        XCTAssertTrue(hit(view, CGPoint(x: 30, y: 10)) === boxes["avatar"], Self.behaviors[3])
    }

    func testALaterNativeStaysUnderTheRaisedView() throws {
        let (view, _) = try makeView(Self.page)
        let scroll = try XCTUnwrap(view.element(id: "scroll"))
        view.scroll(scroll, toOffset: 20, animated: false)
        view.runtime.set("extra", .bool(true))
        view.updateNow()
        CATransaction.flush()
        XCTAssertNotNil(boxes["late"], Self.behaviors[4])
        XCTAssertTrue(try isBlack(view, 70, 72), Self.behaviors[4])
        XCTAssertTrue(hit(view, CGPoint(x: 70, y: 72)) === view, Self.behaviors[4])
    }

    func testTheProfileHeadShapeInsideAPage() throws {
        let avatar = FramedBox()
        let (view, container) = try makeView(Self.page, framed: avatar, configure: {
            $0.backgroundToken = "clear"
            $0.passesThroughUnpainted = true
        })
        let below = NSView(frame: container.bounds)
        container.addSubview(below, positioned: .below, relativeTo: view)
        XCTAssertEqual(avatar.slots.first, NSRect(x: 20, y: 10, width: 100, height: 100), Self.behaviors[7])
        avatar.view.frame = NSRect(x: 10, y: 0, width: 120, height: 120)
        view.updateNow()
        XCTAssertEqual(avatar.view.frame, NSRect(x: 10, y: 0, width: 120, height: 120), Self.behaviors[7])
        XCTAssertTrue(hit(container, CGPoint(x: 70, y: 92)) === view, Self.behaviors[7])
        XCTAssertTrue(hit(container, CGPoint(x: 15, y: 5)) === avatar.view, Self.behaviors[7])
        XCTAssertTrue(hit(container, CGPoint(x: 200, y: 50)) === view, "the scroll keeps the wheel, so the page still takes it")
    }
}

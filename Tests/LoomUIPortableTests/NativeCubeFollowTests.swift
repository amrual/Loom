#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomGeometry
@testable import LoomNavigation
@testable import LoomUI
import XCTest

private final class PortableCubePage: LoomHostFramedControl {
    let view = LoomHostView(frame: .zero)
    var mountHost: LoomHost { view }
    let followsAncestorTransforms: Bool, followsAncestorOpacity: Bool
    init(transforms: Bool = false, opacity: Bool = false) { (followsAncestorTransforms, followsAncestorOpacity) = (transforms, opacity) }
    func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
    func slotChanged(_ frame: CGRect) { view.frame = frame }
}

final class NativeCubeFollowTests: HeldMotionTestCase {
    private static let box = CGRect(x: 270, y: 20, width: 360, height: 640)
    private static let pageFrame = CGRect(x: 0, y: 0, width: 900, height: 700)
    private static let source = """
    state progress = 0.0
    state direction = "left"
    state settle = true
    state on = true
    state tick = 0
    state pages = ["a", "b"]
    ZStack(alignment: .topLeading) {
        Rect().frame(width: 1 + tick, height: 1)
        ZStack(alignment: .topLeading) {
            for page in pages key page {
                Media("page:" + page).frame(width: 900, height: 700).backface(false).id(page)
            }
        }.frame(width: 900, height: 700).cube(on ? ["progress": progress, "direction": direction, "settle": settle, "box": [270, 20, 360, 640]] : nil).id("cube")
    }.frame(width: 900, height: 700)
    """

    private var windows: [LoomViewWindow] = []

    override func setUp() {
        super.setUp()
        pass(2)
    }

    override func tearDown() {
        LoomPortableInput.shared.reducesMotion = false
        for window in windows {
            for subview in window.root.subviews { subview.removeFromSuperview() }
        }
        windows = []
        pass(2)
        super.tearDown()
    }

    private func assertNoAnimations(_ views: LoomHostView..., line: UInt = #line) {
        for view in views { XCTAssertNil(view.layer?.animationKeys(), line: line) }
    }

    private func host(_ source: String? = nil, transforms: Bool = false, opacity: Bool = false) throws -> (LoomView, LoomHostView, LoomHostView) {
        let document = try Document(data: LoomCompiler.compile(source ?? Self.source).encoded())
        let window = LoomViewWindow(size: Self.pageFrame.size)
        var pages: [String: LoomHostView] = [:]
        let view = LoomView(document: document, frame: Self.pageFrame, media: { element, _ in
            let page = PortableCubePage(transforms: transforms, opacity: opacity)
            pages[element.style.image] = page.view
            return page
        }, trust: .app, rendersInitially: false)
        window.root.addSubview(view)
        windows.append(window)
        drawFrame(view)
        return (view, try XCTUnwrap(pages["page:a"]), try XCTUnwrap(pages["page:b"]))
    }

    private func show(_ progress: Double, in view: LoomView) {
        view.runtime.set("progress", .double(progress))
        view.updateNow()
    }

    private func expectedFrame(state: LoomCubeState, face index: Int, at progress: CGFloat, of view: LoomHostView) -> (frame: CGRect, scale: CGSize, visible: Bool, opacity: Double) {
        let center = CGPoint(x: view.frame.midX, y: view.frame.midY)
        let t = LoomCubeGeometry.transform(state: state, face: index, at: progress, in: Self.box).flattened(around: CGPoint(x: Self.box.midX, y: Self.box.midY))
        let scale = CGSize(width: hypot(t.a, t.b), height: hypot(t.c, t.d))
        let size = CGSize(width: view.frame.width * scale.width, height: view.frame.height * scale.height)
        let frame = CGRect(x: t.a * center.x + t.c * center.y + t.tx - size.width / 2, y: t.b * center.x + t.d * center.y + t.ty - size.height / 2, width: size.width, height: size.height)
        let alpha = index == 0 ? 1 - progress : progress
        return (frame, scale, alpha > 0 && t.a * t.d - t.b * t.c > 1e-12, Double(alpha))
    }

    private func assertRect(_ actual: CGRect, _ expected: CGRect, accuracy: CGFloat = 1e-3, line: UInt = #line) {
        XCTAssertEqual(actual.minX, expected.minX, accuracy: accuracy, line: line)
        XCTAssertEqual(actual.minY, expected.minY, accuracy: accuracy, line: line)
        XCTAssertEqual(actual.width, expected.width, accuracy: accuracy, line: line)
        XCTAssertEqual(actual.height, expected.height, accuracy: accuracy, line: line)
    }

    func testHostedStoryPagesFollowCubeDragInBothDirections() throws {
        let (view, a, b) = try host()
        XCTAssertEqual(a.frame, Self.pageFrame)
        XCTAssertEqual(b.frame, Self.pageFrame)
        XCTAssertFalse(a.isHidden)
        XCTAssertTrue(b.isHidden)
        XCTAssertTrue(view.hitTest(CGPoint(x: 450, y: 350)) === a)

        view.runtime.set("settle", .bool(false))
        for direction in ["left", "right"] {
            let state = try XCTUnwrap(LoomCubeState(.record(["direction": .string(direction), "box": .list([270, 20, 360, 640].map(Value.double))])))
            for progress in [0.0, 0.1, 0.35, 0.5, 0.8, 1.0] {
                view.runtime.set("direction", .string(direction))
                show(progress, in: view)
                XCTAssertEqual(a.frame, Self.pageFrame)
                XCTAssertEqual(b.frame, Self.pageFrame)
                for (index, page) in [a, b].enumerated() {
                    let expected = expectedFrame(state: state, face: index, at: CGFloat(progress), of: page)
                    XCTAssertEqual(page.isHidden, !expected.visible, "\(direction) \(progress) face \(index)")
                    if expected.visible {
                        assertRect(page.shownFrame, expected.frame)
                        XCTAssertEqual(page.shownScale.width, expected.scale.width, accuracy: 1e-4)
                        XCTAssertEqual(page.shownScale.height, expected.scale.height, accuracy: 1e-4)
                        XCTAssertEqual(page.shownOpacity, expected.opacity, accuracy: 1e-4)
                        XCTAssertEqual(try XCTUnwrap(page.layer?.presentation()).frame.minX, expected.frame.minX, accuracy: 1e-3)
                    } else {
                        XCTAssertEqual(page.shownOpacity, 0, accuracy: 1e-6)
                    }
                }
            }
            XCTAssertTrue(view.hitTest(CGPoint(x: 450, y: 350)) === b)
        }
    }

    func testNativeTangentWithOffCenterBoxAuthoredOffsetAndParentShear() throws {
        let source = ("state shear = 0.0\n" + Self.source)
            .replacingOccurrences(of: "[270, 20, 360, 640]", with: "[40, 20, 360, 640]")
            .replacingOccurrences(of: ".backface(false).id(page)", with: ".offset(x: 17, y: 9).backface(false).id(page)") + ".anchor(.topLeading).transform(matrix: [1, shear, shear, 1, shear * 140, 0])"
        for follows in [false, true] {
            let (view, a, b) = try host(source, transforms: follows)
            view.runtime.set("settle", .bool(false))
            view.runtime.set("direction", .string("right"))
            show(0.5, in: view)
            let before = [a.shownFrame, b.shownFrame]
            assertRect(before[0], CGRect(x: follows ? 176.882312 : 159.882312, y: follows ? 17.523677 : 8.523677, width: 604.887630, height: 682.451253))
            assertRect(before[1], CGRect(x: follows ? -68.144636 : -85.144636, y: follows ? 17.523677 : 8.523677, width: 592.002065, height: 682.451253))
            view.runtime.set("shear", .double(0.25))
            view.updateNow()
            for (page, initial) in zip([a, b], before) {
                XCTAssertEqual(page.frame, Self.pageFrame)
                assertRect(page.shownFrame, initial.offsetBy(dx: follows ? 35 + 0.25 * initial.midY : 0,
                                                           dy: follows ? 0.25 * initial.midX : 0))
            }
        }
    }

    func testCubeTrailerRejectsBadTagBitsLengthAndNonfiniteAlpha() throws {
        func read(_ bytes: [UInt8]) -> LoomPageSlots.CubePresentation? { var r = LoomRustReader(bytes); return .init(&r) }
        func floats(_ values: [Double]) -> [UInt8] { values.flatMap { value in (0..<8).map { UInt8(truncatingIfNeeded: value.bitPattern >> (8 * $0)) } } }
        let base: [UInt8] = [0xC1, 6] + floats([4, 7, 0.5])
        let value = try XCTUnwrap(read(base))
        XCTAssertEqual(value.reference, CGPoint(x: 4, y: 7))
        XCTAssertEqual(value.alpha, 0.5)
        XCTAssertTrue(value.visible && value.moving)
        XCTAssertEqual(value.pose, .identity)
        let prefix: [UInt8] = [0xC1, 7] + Array(base.dropFirst(2))
        let full = prefix + floats([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 35, 0, 0, 1])
        XCTAssertEqual(read(full)?.pose.m41, 35)
        let bad: [[UInt8]] = [[0xC0] + Array(base.dropFirst()), [0xC1, 0x86] + Array(base.dropFirst(2)), prefix,
                              Array(base.dropLast()), base + [0], [0xC1, 2] + floats([4, 7, .nan])]
        for bytes in bad { XCTAssertNil(read(bytes)) }
    }

    func testNearEdgeBackfaceIsHiddenEvenWithPositiveOpacity() throws {
        let (view, a, b) = try host()
        view.runtime.set("settle", .bool(false))
        let first = try XCTUnwrap(view.element(id: "a")), second = try XCTUnwrap(view.element(id: "b"))
        show(0.01, in: view)
        XCTAssertTrue(view.nativeView(for: first) === a && view.nativeView(for: second) === b)
        XCTAssertNil(b.hitTest(CGPoint(x: 450, y: 350)))
        XCTAssertFalse(a.isHidden)
        XCTAssertTrue(b.isHidden)
        XCTAssertEqual(b.shownOpacity, 0, accuracy: 1e-6)

        show(0.99, in: view)
        XCTAssertTrue(a.isHidden)
        XCTAssertEqual(a.shownOpacity, 0, accuracy: 1e-6)
        XCTAssertFalse(b.isHidden)
        XCTAssertTrue(a.superview === view && b.superview === view)
        XCTAssertNil(a.hitTest(CGPoint(x: 450, y: 350)))
    }

    func testSettleAnimatesOverQuarterSecondAndHidesOutgoingFace() throws {
        let (view, a, b) = try host()
        let state = try XCTUnwrap(LoomCubeState(.record(["direction": .string("left"), "box": .list([270, 20, 360, 640].map(Value.double))])))
        show(0.3, in: view)
        XCTAssertFalse(LoomHostMotion.isRunning)

        show(1.0, in: view)
        XCTAssertTrue(LoomHostMotion.isRunning)
        XCTAssertFalse(a.isHidden)
        XCTAssertFalse(b.isHidden)
        assertNoAnimations(a, b)

        pass(0.05)
        view.runtime.set("tick", .int(1))
        view.updateNow()
        XCTAssertFalse(a.isHidden)
        XCTAssertNil(a.layer?.animationKeys())

        pass(0.075)
        let midProgress: CGFloat = 0.65
        assertRect(a.shownFrame, expectedFrame(state: state, face: 0, at: midProgress, of: a).frame)
        assertRect(b.shownFrame, expectedFrame(state: state, face: 1, at: midProgress, of: b).frame)
        XCTAssertGreaterThan(b.shownOpacity, 0.65)
        XCTAssertLessThan(b.shownOpacity, 0.95)
        XCTAssertEqual(a.shownOpacity + b.shownOpacity, 1, accuracy: 1e-4)

        pass(0.115)
        XCTAssertEqual(a.shownOpacity, 0, accuracy: 1e-6)

        pass(0.02)
        XCTAssertFalse(LoomHostMotion.isRunning)
        assertNoAnimations(a, b)
        XCTAssertTrue(a.isHidden)
        XCTAssertEqual(a.shownOpacity, 0, accuracy: 1e-6)
        XCTAssertFalse(b.isHidden)
        XCTAssertEqual(b.shownFrame, Self.pageFrame)
        XCTAssertEqual(b.shownScale, CGSize(width: 1, height: 1))
        XCTAssertEqual(b.shownOpacity, 1, accuracy: 1e-6)
    }

    func testDragCancelsInFlightSettle() throws {
        let (view, a, b) = try host()
        show(0.3, in: view)
        show(1.0, in: view)
        XCTAssertTrue(LoomHostMotion.isRunning)

        pass(0.05)
        view.runtime.set("settle", .bool(false))
        show(0.5, in: view)
        XCTAssertFalse(LoomHostMotion.isRunning)
        assertNoAnimations(a, b)
        XCTAssertEqual(a.shownOpacity, 0.5, accuracy: 1e-4)
        XCTAssertEqual(b.shownOpacity, 0.5, accuracy: 1e-4)

        view.runtime.set("settle", .bool(true))
        show(1.0, in: view)
        XCTAssertTrue(LoomHostMotion.isRunning)
        pass(0.05)
        show(0.4, in: view)
        XCTAssertFalse(LoomHostMotion.isRunning)
        XCTAssertEqual(a.shownOpacity, 0.6, accuracy: 1e-4)
        XCTAssertEqual(b.shownOpacity, 0.4, accuracy: 1e-4)
    }

    func testReducedMotionSnapsWithoutAnimating() throws {
        LoomPortableInput.shared.reducesMotion = true
        let (view, a, b) = try host()
        show(0.3, in: view)
        show(1.0, in: view)
        XCTAssertFalse(LoomHostMotion.isRunning)
        assertNoAnimations(a, b)
        XCTAssertTrue(a.isHidden)
        XCTAssertFalse(b.isHidden)
        XCTAssertEqual(b.shownFrame, Self.pageFrame)
        XCTAssertEqual(b.shownOpacity, 1, accuracy: 1e-6)
    }

    func testCleanupResetsWhenCubeRemovedOrPageUnmountedOrReleased() throws {
        let (view, a, b) = try host()
        show(0.3, in: view)
        show(1.0, in: view)
        XCTAssertTrue(LoomHostMotion.isRunning)

        view.runtime.set("on", .bool(false))
        view.updateNow()
        XCTAssertFalse(LoomHostMotion.isRunning)
        for page in [a, b] {
            assertNoAnimations(page)
            XCTAssertFalse(page.isHidden)
            XCTAssertEqual(page.shownFrame, Self.pageFrame)
            XCTAssertEqual(page.shownScale, CGSize(width: 1, height: 1))
            XCTAssertEqual(page.shownOpacity, 1, accuracy: 1e-6)
        }

        view.runtime.set("on", .bool(true))
        view.runtime.set("settle", .bool(false))
        show(0.0, in: view)
        XCTAssertTrue(b.isHidden)
        view.runtime.set("pages", .list([.string("a")]))
        view.updateNow()
        XCTAssertFalse(b.isHidden)
        XCTAssertEqual(b.shownOpacity, 1, accuracy: 1e-6)

        show(0.5, in: view)
        XCTAssertLessThan(a.shownScale.width, 0.9)
        let elementA = try XCTUnwrap(view.element(id: "a"))
        XCTAssertTrue(view.releaseNative(for: elementA) === a)
        XCTAssertFalse(a.isHidden)
        XCTAssertEqual(a.shownFrame, Self.pageFrame)
        XCTAssertEqual(a.shownScale, CGSize(width: 1, height: 1))
        XCTAssertEqual(a.shownOpacity, 1, accuracy: 1e-6)

        let source = Self.source.replacingOccurrences(of: ".backface(false)", with: ".opacity(0.5).backface(false)") + ".opacity(0.75)"
        let (other, front, back) = try host(source, opacity: true)
        other.runtime.set("settle", .bool(false))
        show(0.5, in: other)
        for page in [front, back] { XCTAssertEqual(page.shownOpacity, 0.375, accuracy: 1e-4) }
        other.runtime.set("on", .bool(false))
        other.updateNow()
        for page in [front, back] { XCTAssertEqual(page.shownOpacity, 0.375, accuracy: 1e-4) }
    }

    func testRegularMediaControlWithoutExplicitBoxFollowsShiftedCube() throws {
        let source = """
        state progress = 0.4
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Media("first").frame(width: 200, height: 120)
                Media("second").frame(width: 200, height: 120)
            }.frame(width: 200, height: 120).margin(leading: 40, top: 30).cube(["progress": progress, "direction": "right", "settle": false])
        }.frame(width: 300, height: 200)
        """
        let window = LoomViewWindow(size: CGSize(width: 300, height: 200))
        var hosts: [String: LoomHostView] = [:]
        let view = LoomView(document: try LoomCompiler.compile(source), frame: window.root.bounds, media: { element, _ in
            let host = LoomHostView(frame: .zero)
            hosts[element.style.image] = host
            return LoomHostedControl(host)
        }, trust: .app, rendersInitially: false)
        window.root.addSubview(view)
        windows.append(window)
        view.updateNow()
        let first = try XCTUnwrap(hosts["first"]), second = try XCTUnwrap(hosts["second"])
        let expectedSlot = CGRect(x: 40, y: 30, width: 200, height: 120)
        XCTAssertEqual(first.frame, expectedSlot)
        XCTAssertEqual(second.frame, expectedSlot)
        XCTAssertGreaterThan(first.shownFrame.midX, expectedSlot.midX)
        XCTAssertLessThan(second.shownFrame.midX, expectedSlot.midX)
        XCTAssertLessThan(first.shownScale.width, 0.9)
        XCTAssertLessThan(second.shownScale.width, 0.9)
        XCTAssertEqual(first.shownOpacity, 0.6, accuracy: 1e-4)
        XCTAssertEqual(second.shownOpacity, 0.4, accuracy: 1e-4)
    }
}
#endif

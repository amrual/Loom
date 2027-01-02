import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class DrawerTests: LoomUITestCase {
    var savedReduce: (() -> Bool)?

    override func setUp() {
        savedReduce = LoomDrawer.reducesMotion
        LoomDrawer.reducesMotion = { false }
    }

    override func tearDown() {
        if let savedReduce { LoomDrawer.reducesMotion = savedReduce }
        super.tearDown()
    }

    private func makeParent(width: CGFloat = 800) -> NSView {
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: width, height: 500))
        let root = NSView(frame: NSRect(x: 0, y: 0, width: width, height: 500))
        window.contentView = root
        windows.append(window)
        return root
    }

    private func page(_ text: String = "Menu") throws -> LoomMacPageView {
        let doc = try LoomCompiler.compile("""
        state count = 0
        VStack { Text("\(text)"); Button("More") { count += 1; emit("more") }.id("more") }.fillWidth().fillHeight().background(.card)
        """)
        return openPage(document: doc, frame: .zero, trust: .user, rendersInitially: false)
    }

    private func assertCurve(_ timing: CAMediaTimingFunction?, _ expected: [Float], line: UInt = #line) {
        var values: [Float] = []
        for index in 1...2 {
            var point: [Float] = [0, 0]
            timing?.getControlPoint(at: index, values: &point)
            values += point
        }
        for (a, b) in zip(values, expected) { XCTAssertEqual(a, b, accuracy: 0.0001, line: line) }
    }

    private func slide(_ view: LoomMacPageView) -> CGFloat {
        view.layer?.presentation()?.frame.minX ?? .nan
    }

    private func scrimLayer(_ drawer: LoomDrawer) -> CALayer? {
        drawer.view.attachmentLayer(id: "scrim")
    }

    @MainActor func testThePanelSlidesInFromTheLeadingEdgeOnTheMotionCurve() throws {
        let parent = makeParent()
        let content = try page()
        let drawer = LoomDrawer(content: content, motion: .named("desktop", milliseconds: 250))
        drawer.rightToLeft = false
        let layer = try XCTUnwrap(content.layer)
        layer.speed = 0
        layer.timeOffset = 1
        drawer.present(in: parent)
        XCTAssertEqual(content.frame, CGRect(x: 0, y: 0, width: 304, height: 500))
        let slideAnimation = try XCTUnwrap(content.layer?.animation(forKey: "position") as? CABasicAnimation)
        XCTAssertEqual(slideAnimation.duration, 0.25)
        assertCurve(slideAnimation.timingFunction, [0.16, 0.72, 0.24, 1])
        let from = try XCTUnwrap((slideAnimation.fromValue as? NSValue)?.pointValue)
        let to = try XCTUnwrap((slideAnimation.toValue as? NSValue)?.pointValue)
        XCTAssertEqual(from.x - to.x, -304, accuracy: 0.01)
        var samples: [CGFloat] = []
        for _ in 0..<32 {
            layer.timeOffset += 1.0 / 120
            CATransaction.flush()
            samples.append(slide(content))
        }
        XCTAssertLessThan(samples[0], -100)
        XCTAssertEqual(samples.last ?? .nan, 0, accuracy: 0.5)
        XCTAssertEqual(samples, samples.sorted())
        let scrim = try XCTUnwrap(scrimLayer(drawer))
        let fade = try XCTUnwrap(scrim.animation(forKey: "opacity") as? CAKeyframeAnimation)
        XCTAssertEqual(fade.duration, 0.25, accuracy: 0.001)
        XCTAssertEqual((fade.values?.first as? NSNumber)?.doubleValue ?? .nan, 0, accuracy: 0.001)
        XCTAssertEqual((fade.values?.last as? NSNumber)?.doubleValue ?? .nan, 0.32, accuracy: 0.001)
        XCTAssertEqual(Double(scrim.opacity), 0.32, accuracy: 0.001)
        XCTAssertFalse(try XCTUnwrap(drawer.view as? LoomMacPageView).frameClock.isRunning)
    }

    @MainActor func testDismissReversesFromTheCurrentPositionOnTheExitCurve() throws {
        let parent = makeParent()
        let content = try page()
        let drawer = LoomDrawer(content: content, motion: .named("desktop"))
        drawer.rightToLeft = false
        let layer = try XCTUnwrap(content.layer)
        layer.speed = 0
        layer.timeOffset = 1
        drawer.present(in: parent)
        layer.timeOffset += 6.0 / 120
        CATransaction.flush()
        let midway = slide(content)
        drawer.dismiss()
        let back = try XCTUnwrap(content.layer?.animation(forKey: "position") as? CABasicAnimation)
        let from = try XCTUnwrap((back.fromValue as? NSValue)?.pointValue)
        let to = try XCTUnwrap((back.toValue as? NSValue)?.pointValue)
        let anchor = (content.layer?.anchorPoint.x ?? 0) * content.bounds.width
        XCTAssertEqual(from.x - anchor, midway, accuracy: 0.5)
        XCTAssertEqual(to.x - anchor, -304, accuracy: 0.5)
        assertCurve(back.timingFunction, [0.4, 0, 0.8, 0.4])
        XCTAssertTrue(drawer.isClosing)
    }

    func testADrawerOpenedAgainWhileItClosesComesFromTheEdge() throws {
        let parent = makeParent(), content = try page()
        let drawer = LoomDrawer(content: content, motion: .named("desktop", milliseconds: 200))
        drawer.rightToLeft = false
        drawer.present(in: parent)
        RunLoop.main.run(until: Date().addingTimeInterval(0.25))
        drawer.dismiss()
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        drawer.present(in: parent)
        let slide = try XCTUnwrap(content.layer?.animation(forKey: "position") as? CABasicAnimation)
        let from = try XCTUnwrap((slide.fromValue as? NSValue)?.pointValue), to = try XCTUnwrap((slide.toValue as? NSValue)?.pointValue)
        XCTAssertEqual(from.x - to.x, -304, accuracy: 0.01)
        let fade = try XCTUnwrap(scrimLayer(drawer)?.animation(forKey: "opacity") as? CAKeyframeAnimation)
        XCTAssertEqual((fade.values?.first as? NSNumber)?.doubleValue ?? .nan, 0, accuracy: 0.001)
        XCTAssertEqual((fade.values?.last as? NSNumber)?.doubleValue ?? .nan, 0.32, accuracy: 0.001)
        drawer.removeImmediately()
    }

    func testMotionIsHandedToCoreAnimationOnceWithoutMainThreadFrameWork() throws {
        let parent = makeParent()
        let content = try page()
        let drawer = LoomDrawer(content: content, motion: .named("desktop", milliseconds: 200))
        drawer.rightToLeft = false
        drawer.present(in: parent)
        let page = try XCTUnwrap(drawer.view as? LoomMacPageView)
        var passes = page.renderPasses
        RunLoop.main.run(until: Date().addingTimeInterval(0.08))
        XCTAssertEqual(page.renderPasses, passes)
        XCTAssertFalse(try XCTUnwrap(drawer.view as? LoomMacPageView).frameClock.isRunning)
        drawer.dismiss()
        XCTAssertGreaterThan(page.renderPasses, passes)
        XCTAssertTrue(drawer.isClosing)
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
        passes = page.renderPasses
        RunLoop.main.run(until: Date().addingTimeInterval(0.06))
        XCTAssertEqual(page.renderPasses, passes)
        XCTAssertFalse(try XCTUnwrap(drawer.view as? LoomMacPageView).frameClock.isRunning)
        drawer.present(in: parent)
        XCTAssertGreaterThan(page.renderPasses, passes)
        XCTAssertFalse(drawer.isClosing)
        RunLoop.main.run(until: Date().addingTimeInterval(0.22))
        XCTAssertTrue(drawer.view.superview === parent)
        drawer.removeImmediately()
    }

    func testWorkRightAfterDismissingDoesNotCutTheSlideOut() throws {
        let parent = makeParent()
        let drawer = LoomDrawer(content: try page(), motion: .named("desktop", milliseconds: 200))
        var dismissed: Date?
        drawer.onDismiss = { dismissed = Date() }
        drawer.present(in: parent)
        drawer.dismiss()
        Thread.sleep(forTimeInterval: 0.3)
        let shown = Date()
        RunLoop.main.run(until: shown.addingTimeInterval(0.1))
        XCTAssertNil(dismissed)
        RunLoop.main.run(until: shown.addingTimeInterval(1))
        XCTAssertGreaterThan(try XCTUnwrap(dismissed).timeIntervalSince(shown), 0.19)
        XCTAssertNil(drawer.view.superview)
    }

    func testADrawerOutsideAWindowStillLeaves() throws {
        let parent = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 500))
        let drawer = LoomDrawer(content: try page())
        var dismissed = 0
        drawer.onDismiss = { dismissed += 1 }
        drawer.present(in: parent)
        drawer.dismiss()
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertEqual(dismissed, 1)
        XCTAssertNil(drawer.view.superview)
    }

    func testTheWindowLeavingWhileTheDrawerClosesRemovesIt() throws {
        let parent = makeParent()
        let drawer = LoomDrawer(content: try page())
        var dismissed = 0
        drawer.onDismiss = { dismissed += 1 }
        drawer.present(in: parent)
        drawer.dismiss()
        parent.removeFromSuperview()
        XCTAssertEqual(dismissed, 1)
        XCTAssertNil(drawer.view.superview)
    }

    func testAReopenedDrawerCanBeDismissedAgain() throws {
        LoomDrawer.reducesMotion = { true }
        let parent = makeParent()
        let drawer = LoomDrawer(content: try page())
        drawer.present(in: parent)
        drawer.dismiss()
        XCTAssertNil(drawer.view.superview)
        drawer.present(in: parent)
        XCTAssertFalse(drawer.isClosing)
        drawer.dismiss()
        XCTAssertNil(drawer.view.superview)
    }

    func testDrawerLeavesTheScrimVisibleOutsideThePanel() throws {
        LoomDrawer.reducesMotion = { true }
        let parent = makeParent()
        let drawer = LoomDrawer(content: try page())
        drawer.scrimOpacity = 0.4
        drawer.present(in: parent)
        defer { drawer.removeImmediately() }
        for theme in [LoomTheme.light, .dark] {
            drawer.view.replaceTheme(theme)
            drawer.view.updateNow()
            XCTAssertEqual(try XCTUnwrap(drawer.view as? LoomMacPageView).content.backgroundColor?.alpha ?? 0, 0)
            let scrim = try XCTUnwrap(scrimLayer(drawer))
            XCTAssertEqual(Double(scrim.opacity), 0.4, accuracy: 0.001)
            XCTAssertEqual(scrim.backgroundColor?.alpha ?? 0, 1, accuracy: 0.001)
            XCTAssertEqual(try XCTUnwrap(drawer.content as? LoomMacPageView).content.backgroundColor?.alpha, 1)
        }
    }

    func testReduceMotionPresentsAndRemovesAtOnce() throws {
        LoomDrawer.reducesMotion = { true }
        let parent = makeParent()
        let drawer = LoomDrawer(content: try page())
        var dismissed = 0
        drawer.onDismiss = { dismissed += 1 }
        drawer.present(in: parent)
        XCTAssertNil(drawer.content.layer?.animation(forKey: "position"))
        XCTAssertNil(scrimLayer(drawer)?.animation(forKey: "opacity"))
        drawer.dismiss()
        XCTAssertNil(drawer.view.superview)
        XCTAssertEqual(dismissed, 1)
    }

    func testEscapeDismissesOtherKeysAreSwallowedAndCommandKeysPass() throws {
        LoomDrawer.reducesMotion = { true }
        let parent = makeParent()
        let drawer = LoomDrawer(content: try page())
        drawer.present(in: parent)
        func key(_ code: UInt16, _ chars: String, _ flags: NSEvent.ModifierFlags = []) -> NSEvent {
            NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: parent.window?.windowNumber ?? 0, context: nil, characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)!
        }
        XCTAssertTrue(drawer.consumesKey(key(0, "a")))
        XCTAssertFalse(drawer.consumesKey(key(12, "q", .command)))
        XCTAssertNotNil(drawer.view.superview)
        XCTAssertTrue(drawer.consumesKey(key(53, "\u{1b}")))
        XCTAssertNil(drawer.view.superview)
    }

    func testAClickOutsideThePanelDismissesAndInsideDoesNot() throws {
        LoomDrawer.reducesMotion = { true }
        let parent = makeParent()
        let drawer = LoomDrawer(content: try page())
        drawer.rightToLeft = false
        drawer.present(in: parent)
        func click(_ x: CGFloat) -> NSEvent {
            NSEvent.mouseEvent(with: .leftMouseDown, location: NSPoint(x: x, y: 100), modifierFlags: [], timestamp: 0, windowNumber: parent.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        }
        drawer.view.mouseDown(with: click(100))
        XCTAssertNotNil(drawer.view.superview)
        drawer.view.mouseDown(with: click(600))
        XCTAssertNil(drawer.view.superview)
    }

    func testAButtonOfAUserPageIsPressedInTheDrawer() throws {
        LoomDrawer.reducesMotion = { true }
        let parent = makeParent(), content = try page()
        let drawer = LoomDrawer(content: content)
        drawer.rightToLeft = false
        drawer.present(in: parent)
        parent.layoutSubtreeIfNeeded()
        content.updateNow()
        var direct: [Bool] = []
        content.onEmit = { [weak content] _, _ in direct.append(content?.runtime.isHandlingDirectInput == true) }
        let actions = content.session.userActions
        let button = try XCTUnwrap(content.pageRect(id: "more"))
        let spot = content.convert(NSPoint(x: button.midX, y: button.midY), to: nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = NSEvent.mouseEvent(with: type, location: spot, modifierFlags: [], timestamp: 0, windowNumber: parent.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
            type == .leftMouseDown ? content.mouseDown(with: event) : content.mouseUp(with: event)
        }
        XCTAssertEqual(content.runtime.value(of: "count"), .int(1))
        XCTAssertEqual(direct, [true])
        XCTAssertFalse(content.runtime.isHandlingDirectInput)
        XCTAssertEqual(content.session.userActions, actions + 1)
    }

    func testResizeKeepsTheChildAndItsStateAndRightToLeftUsesTheTrailingEdge() throws {
        LoomDrawer.reducesMotion = { true }
        let parent = makeParent()
        let content = try page()
        let drawer = LoomDrawer(content: content)
        drawer.rightToLeft = true
        drawer.present(in: parent)
        content.runtime.set("count", .int(3))
        parent.setFrameSize(NSSize(width: 300, height: 400))
        drawer.view.layoutSubtreeIfNeeded()
        XCTAssertTrue(drawer.content === content)
        XCTAssertEqual(content.runtime.value(of: "count"), .int(3))
        XCTAssertEqual(content.frame, CGRect(x: 36, y: 0, width: 264, height: 400))
        let next = try page("Other")
        drawer.replaceContent(next)
        XCTAssertNil(content.superview)
        XCTAssertTrue(next.superview === drawer.view)
        XCTAssertEqual(next.frame, CGRect(x: 36, y: 0, width: 264, height: 400))
    }

    func testAPresentedDrawerLivesUntilItIsDismissedAndTakesOnlyTheScrimAndPanelHits() throws {
        LoomDrawer.reducesMotion = { true }
        let parent = makeParent()
        let content = try page()
        weak var weakDrawer: LoomDrawer?
        var dismissed = 0
        autoreleasepool {
            let drawer = LoomDrawer(content: content)
            drawer.rightToLeft = false
            drawer.onDismiss = { dismissed += 1 }
            drawer.present(in: parent)
            weakDrawer = drawer
        }
        let shown = try XCTUnwrap(weakDrawer?.view)
        autoreleasepool { XCTAssertTrue(LoomDrawer.hosting(shown) === weakDrawer) }
        XCTAssertTrue(shown.superview === parent)
        XCTAssertEqual(shown.frame, parent.bounds)
        XCTAssertTrue(shown.hitTest(NSPoint(x: 600, y: 100)) === shown)
        XCTAssertTrue(shown.hitTest(NSPoint(x: 100, y: 100))?.isDescendant(of: content) == true)
        let secondPage = try page("Second")
        let second = autoreleasepool {
            let second = LoomDrawer(content: secondPage)
            second.present(in: parent)
            return second
        }
        XCTAssertNil(shown.superview)
        XCTAssertEqual(dismissed, 1)
        XCTAssertNil(weakDrawer)
        XCTAssertTrue(second.view.superview === parent)
        second.dismiss()
        XCTAssertNil(second.view.superview)
    }

    func testAClosingDrawerLetsClicksThrough() throws {
        let parent = makeParent()
        let drawer = LoomDrawer(content: try page(), motion: .named("desktop"))
        drawer.rightToLeft = false
        drawer.present(in: parent)
        XCTAssertNotNil(drawer.view.hitTest(NSPoint(x: 600, y: 100)))
        drawer.dismiss()
        XCTAssertTrue(drawer.isClosing)
        XCTAssertNil(drawer.view.hitTest(NSPoint(x: 600, y: 100)))
        XCTAssertNil(drawer.view.hitTest(NSPoint(x: 100, y: 100)))
    }

    func testKeyMonitorSwallowsPlainKeysAndEscapeInsteadOfForwardingThem() throws {
        final class RecordingWindow: NSWindow {
            var seenKeyCodes: [UInt16] = []
            override var canBecomeKey: Bool { true }
            override func sendEvent(_ event: NSEvent) {
                if event.type == .keyDown { seenKeyCodes.append(event.keyCode) }
                super.sendEvent(event)
            }
        }
        LoomDrawer.reducesMotion = { true }
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 500))
        let window = RecordingWindow(root)
        window.makeKeyAndOrderFront(nil)
        windows.append(window)
        let drawer = LoomDrawer(content: try page())
        drawer.present(in: root)
        defer { drawer.removeImmediately() }
        let plain = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, characters: "a", charactersIgnoringModifiers: "a", isARepeat: false, keyCode: 0))
        let command = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.command], timestamp: 0, windowNumber: window.windowNumber, context: nil, characters: "k", charactersIgnoringModifiers: "k", isARepeat: false, keyCode: 40))
        let escape = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, characters: "\u{1B}", charactersIgnoringModifiers: "\u{1B}", isARepeat: false, keyCode: 53))
        NSApp.sendEvent(plain)
        NSApp.sendEvent(command)
        NSApp.sendEvent(escape)
        XCTAssertEqual(window.seenKeyCodes, [40])
        XCTAssertNil(drawer.view.superview)
    }
}

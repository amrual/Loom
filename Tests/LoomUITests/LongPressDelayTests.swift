import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LongPressDelayTests: LoomUITestCase {
    var scheduled: [(delay: TimeInterval, item: DispatchWorkItem)] = []
    var savedSchedule: ((TimeInterval, DispatchWorkItem) -> Void)?

    override func setUp() {
        savedSchedule = LoomMacPageView.scheduleLongPressWork
        LoomMacPageView.scheduleLongPressWork = { [unowned self] delay, item in self.scheduled.append((delay, item)) }
    }

    override func tearDown() {
        if let savedSchedule { LoomMacPageView.scheduleLongPressWork = savedSchedule }
        scheduled = []
        super.tearDown()
    }

    private func makeView(_ modifier: String = ".onLongPress(delay: 0.25) { holds += 1 }") throws -> LoomMacPageView {
        return shown(try openPage("""
        state holds = 0
        state taps = 0
        state drags = []
        state ends = 0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 100, height: 100)
                .onTap { taps += 1 }
                \(modifier)
                .onDrag { if ended { ends += 1 } else { drags = drags + [dx] } }
                .id("tile")
        }
        """, width: 300, height: 200, encoded: true))
    }

    func testHoldUsesThePerViewDelayThenDragsOnEveryMoveAndNeverTaps() throws {
        let view = try makeView()
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 50, y: 50)))
        XCTAssertEqual(scheduled.map(\.delay), [0.25])
        scheduled.first?.item.perform()
        XCTAssertEqual(int(view, "holds"), 1)
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 51, y: 50)))
        XCTAssertEqual(view.runtime.value(of: "drags"), .list([.double(1)]))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 51, y: 50)))
        XCTAssertEqual(int(view, "ends"), 1)
        XCTAssertEqual(int(view, "taps"), 0)
        XCTAssertEqual(int(view, "holds"), 1)
    }

    func testReleaseRightAfterTheHoldEndsTheDragWithoutTapping() throws {
        let view = try makeView()
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 50, y: 50)))
        scheduled.first?.item.perform()
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 50, y: 50)))
        XCTAssertEqual(int(view, "ends"), 1)
        XCTAssertEqual(int(view, "taps"), 0)
    }

    func testAShortClickStillTaps() throws {
        let view = try makeView()
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 50, y: 50)))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 50, y: 50)))
        scheduled.first?.item.perform()
        XCTAssertEqual(int(view, "taps"), 1)
        XCTAssertEqual(int(view, "holds"), 0)
        XCTAssertEqual(int(view, "ends"), 0)
    }

    func testWithoutADelayTheViewWideDelayAppliesAndTheDragKeepsItsThreshold() throws {
        let view = try makeView(".onLongPress { holds += 1 }")
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 50, y: 50)))
        XCTAssertEqual(scheduled.map(\.delay), [LoomPointerPress.holdDelay])
        scheduled.first?.item.perform()
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 51, y: 50)))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 51, y: 50)))
        XCTAssertEqual(int(view, "holds"), 1)
        XCTAssertEqual(view.runtime.value(of: "drags"), .list([]))
        XCTAssertEqual(int(view, "ends"), 0)
        XCTAssertEqual(int(view, "taps"), 0)
    }

    func testTheLongPressDelayModifierMatchesTheArgument() throws {
        let view = try makeView(".onLongPress { holds += 1 }.longPressDelay(0.5)")
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 50, y: 50)))
        XCTAssertEqual(scheduled.map(\.delay), [0.5])
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 50, y: 50)))
    }
}

extension PageInteractionTests {
    func testTabAnnouncesRevealedButtons() throws {
        let page = try shown(openPage(Self.fixture("interaction-tab-reveals-the-focused-button-through-nested-scroll-views"), width: 300, height: 400))
        XCTAssertTrue(page.window?.makeFirstResponder(page) == true)
        XCTAssertTrue(page.automationKey("tab"))
        XCTAssertTrue(page.automationKey("tab"))
        XCTAssertTrue(try XCTUnwrap(spokenElement(page, where: { $0.style.id == "nested" })) === page.accessibilityFocusedUIElement as? LoomAccessibilityElement)
        XCTAssertTrue(page.automationKey("shift+tab"))
        XCTAssertTrue(try XCTUnwrap(spokenElement(page, where: { $0.style.id == "first" })) === page.accessibilityFocusedUIElement as? LoomAccessibilityElement)
    }

    func testEditorSelectionAndKeyboardFocusSurviveGiftPress() throws {
        for queued in [false, true] {
            let name = queued ? "window-pointer-focus-opt-in-preserves-the-editor-and-keeps-keyboard-focus" : "pointer-focus-opt-in-preserves-an-editor-within-the-region"
            let page = try shown(openPage(Self.fixture("interaction-\(name)"), width: 300, height: 400))
            let window = try XCTUnwrap(page.window)
            let editor = NSTextView(frame: CGRect(x: 190, y: 260, width: 80, height: 80))
            editor.string = "selected text"
            let container = layerBackedView()
            container.frame = page.frame
            window.contentView = container
            container.addSubview(page)
            container.addSubview(editor)
            let selection = NSRange(location: 0, length: 8)
            let gift = CGPoint(x: 20, y: 15)
            let outside = CGPoint(x: 95, y: 60)
            XCTAssertTrue(window.makeFirstResponder(editor))
            editor.setSelectedRange(selection)
            if queued {
                window.orderBack(nil)
                XCTAssertTrue(window.makeFirstResponder(editor))
                editor.setSelectedRange(selection)
                try XCTSkipIf(window.windowNumber <= 0, "WindowServer is unavailable")
                page.preservesPointerFocus = { [weak page] in page?.pageRect(id: "gift")?.contains($0) == true }
                func enqueue(_ input: NSEvent, _ mask: NSEvent.EventTypeMask) throws -> NSEvent {
                    NSApplication.shared.postEvent(input, atStart: true)
                    return try XCTUnwrap(NSApplication.shared.nextEvent(matching: mask, until: .distantPast, inMode: .default, dequeue: true))
                }
                for location in [gift, outside] {
                    window.sendEvent(try enqueue(event(page, .leftMouseDown, location), .leftMouseDown))
                    window.sendEvent(try enqueue(event(page, .leftMouseUp, location), .leftMouseUp))
                    if location == gift {
                        XCTAssertTrue(window.firstResponder === editor)
                        XCTAssertEqual(editor.selectedRange(), selection)
                        XCTAssertEqual(int(page, "taps"), 1)
                    }
                }
                XCTAssertTrue(window.firstResponder === page)
                XCTAssertTrue(window.makeFirstResponder(editor))
                let tab = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                    windowNumber: window.windowNumber, context: nil, characters: "\t", charactersIgnoringModifiers: "\t", isARepeat: false, keyCode: 48))
                let key = try enqueue(tab, .keyDown)
                XCTAssertTrue(window.makeFirstResponder(page))
                page.keyDown(with: key)
                XCTAssertTrue(try XCTUnwrap(spokenElement(page, where: { $0.style.id == "gift" })) === page.accessibilityFocusedUIElement as? LoomAccessibilityElement)
            } else {
                click(page, gift)
                XCTAssertTrue(window.firstResponder === page)
                XCTAssertEqual(int(page, "taps"), 1)
                page.preservesPointerFocus = { $0.y < 40 }
                XCTAssertTrue(window.makeFirstResponder(editor))
                editor.setSelectedRange(selection)
                click(page, gift)
                click(page, CGPoint(x: 95, y: 15))
                page.mouseDown(with: event(page, .leftMouseDown, gift, flags: .control))
                page.mouseUp(with: event(page, .leftMouseUp, gift, flags: .control))
                XCTAssertTrue(window.firstResponder === editor)
                XCTAssertEqual(editor.selectedRange(), selection)
                XCTAssertEqual(int(page, "taps"), 2)
                click(page, outside)
                XCTAssertTrue(window.firstResponder === page)
                XCTAssertEqual(int(page, "taps"), 2)
            }
        }
    }

    func testStationaryPressStillActivatesAndCanRestoreScaling() throws {
        let previous = LoomPlatformView.allowsPressScaling
        defer { LoomPlatformView.allowsPressScaling = previous }
        let view = try hostedPage(Self.fixture("interaction-stationary-press-still-activates-and-can-restore-scaling"))
        let action = try XCTUnwrap(view.element(id: "action"))
        let playing = { view.attachmentLayers(id: "action").map { $0.animationKeys() ?? [] } }
        let point = CGPoint(x: view.rect(of: action).midX, y: view.rect(of: action).midY)
        var taps = 0
        view.onEmit = { name, _ in if name == "forward" { taps += 1 } }
        LoomPlatformView.allowsPressScaling = false
        view.updateNow()
        for _ in 0..<2 {
            view.mouseDown(with: event(view, .leftMouseDown, point))
            XCTAssertEqual(playing(), [[]])
            XCTAssertNil(view.layer?.animation(forKey: "loom.pressScale"))
            view.mouseUp(with: event(view, .leftMouseUp, point))
        }
        XCTAssertEqual(taps, 2)
        XCTAssertTrue(view.pressRow(action, on: true))
        XCTAssertEqual(playing(), [[]])
        XCTAssertTrue(view.pressRow(action, on: false))
        LoomPlatformView.allowsPressScaling = true
        XCTAssertTrue(view.pressRow(action, on: true))
        XCTAssertEqual(playing(), [["loom.pressScale"]])
        XCTAssertTrue(view.pressRow(action, on: false))
    }

    func testStandaloneButtonKeepsItsMorphSourcePressedThroughActivation() throws {
        let frame = CGRect(x: 0, y: 0, width: 31, height: 29)
        let window = NonRetinaWindow(frame: frame)
        defer { window.close() }
        let document = try LoomCompiler.compile(Self.fixture("interaction-standalone-button-keeps-its-morph-source-pressed-through-activation"))
        let view = openPage(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame, trust: .app, rendersInitially: false)
        window.contentView = view
        view.updateNow()

        let source = try XCTUnwrap(view.layer)
        let trigger = try XCTUnwrap(view.attachmentLayer(id: "trigger"))
        var pressedAtActivation = false
        view.onEmit = { name, _ in
            if name == "open" {
                pressedAtActivation = source.animation(forKey: "loom.pressScale")?.isRemovedOnCompletion == false
            }
        }

        let point = CGPoint(x: 15, y: 15)
        view.mouseDown(with: event(view, .leftMouseDown, point))
        XCTAssertNil(trigger.animation(forKey: "loom.pressScale"))
        let spring = try XCTUnwrap(source.animation(forKey: "loom.pressScale") as? CASpringAnimation)
        XCTAssertEqual(spring.keyPath, "transform")
        XCTAssertEqual(spring.duration / Double(spring.speed), 0.3, accuracy: 0.0001)

        let target = try XCTUnwrap(spring.toValue as? NSValue).caTransform3DValue
        let center = CGPoint(x: 15 - source.bounds.width * source.anchorPoint.x, y: 14 - source.bounds.height * source.anchorPoint.y)
        let transformed = center.applying(CATransform3DGetAffineTransform(target))
        XCTAssertEqual(target.m11, 1.03, accuracy: 0.0001)
        XCTAssertEqual(target.m22, 1.03, accuracy: 0.0001)
        XCTAssertEqual(transformed.x, center.x, accuracy: 0.0001)
        XCTAssertEqual(transformed.y, center.y, accuracy: 0.0001)

        view.mouseUp(with: event(view, .leftMouseUp, point))
        XCTAssertTrue(pressedAtActivation)
        let release = try XCTUnwrap(source.animation(forKey: "loom.pressScale") as? CASpringAnimation)
        XCTAssertTrue(release.isRemovedOnCompletion)
        let releasedTransform = try XCTUnwrap(release.toValue as? NSValue).caTransform3DValue
        XCTAssertTrue(CATransform3DIsIdentity(releasedTransform))
    }

    func testDisabledSliderFinishesAnActiveScrubWithoutSeeking() throws {
        let view = try hostedPage(Self.fixture("interaction-disabled-slider-finishes-an-active-scrub-without-seeking"))
        var events: [String] = []
        view.onEmit = { [weak view] name, args in
            let event = args.first?.asString ?? name
            events.append(event)
            if event == "end" {
                XCTAssertEqual(args.last, .null)
                view?.runtime.set("locked", .bool(false))
                view?.updateNow()
            }
        }
        let slider = try XCTUnwrap(view.element(id: "bar"))
        let frame = view.rect(of: slider)
        let start = CGPoint(x: frame.minX + frame.width / 4, y: frame.midY)
        let end = CGPoint(x: frame.maxX - 8, y: frame.midY)
        view.mouseMoved(with: event(view, .mouseMoved, start))
        view.updateNow()
        XCTAssertEqual(events, ["hover"])
        view.mouseDown(with: event(view, .leftMouseDown, start))
        view.updateNow()
        XCTAssertEqual(events, ["hover", "start", "move"])
        XCTAssertEqual(try linearBarState(view, id: "bar").progress, 0.25, accuracy: 0.01)
        set(view, "locked", .bool(true))
        view.mouseDragged(with: event(view, .leftMouseDragged, end))
        view.mouseUp(with: event(view, .leftMouseUp, end))
        view.updateNow()
        XCTAssertEqual(events, ["hover", "start", "move", "end"])
        XCTAssertFalse(slider.style.disabled)
        XCTAssertEqual(try linearBarState(view, id: "bar").progress, 0.5, accuracy: 0.01)
    }

    private final class PointerWindow: NSWindow {
        var cursor = CGPoint.zero
        override var mouseLocationOutsideOfEventStream: NSPoint { cursor }
    }

    func testWindowLongPressUsesHalfOpenNativeSlopAndCurrentTarget() throws {
        let frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        let window = PointerWindow(frame: frame)
        defer { window.close() }
        let source = try Self.fixture("interaction-window-long-press-uses-half-open-native-slop-and-current-target")
        var view = try hostedPage(source)
        let container = layerBackedView()
        container.frame = frame
        window.contentView = container
        container.addSubview(view)
        let center = CGPoint(x: 20, y: 15)
        let edge = CGPoint(x: 0.75, y: 15)
        let nestedEdge = CGPoint(x: 59.25, y: 15)

        let savedSchedule = LoomPlatformView.scheduleLongPressWork
        var pendingLongPress: DispatchWorkItem?
        LoomPlatformView.scheduleLongPressWork = { _, item in pendingLongPress = item }
        defer { LoomPlatformView.scheduleLongPressWork = savedSchedule }

        func hold(at point: CGPoint, actualDelta: CGPoint, deliverEvent: Bool,
                  coveredByNativeButton: Bool = false, coveringRelease: Bool = false, waitForDeadline: Bool = true,
                  moveWindow: Bool = false, releaseModifiers: NSEvent.ModifierFlags = [],
                  expectLongPress: Bool, expectTap: Bool? = nil, line: UInt = #line) {
            let taps = view.runtime.value(of: "taps")?.asInt ?? 0
            let holds = view.runtime.value(of: "holds")?.asInt ?? 0
            pendingLongPress = nil
            let down = event(view, .leftMouseDown, point)
            window.cursor = down.locationInWindow
            view.mouseDown(with: down)
            window.cursor = CGPoint(x: down.locationInWindow.x + actualDelta.x, y: down.locationInWindow.y + actualDelta.y)
            if deliverEvent {
                let draggedPoint = view.convert(window.cursor, from: nil)
                view.mouseDragged(with: event(view, .leftMouseDragged, draggedPoint))
            }
            let button = coveredByNativeButton ? NSButton(frame: CGRect(origin: .zero, size: CGSize(width: 12, height: 12))) : nil
            if let button {
                let point = container.convert(window.cursor, from: nil)
                button.setFrameOrigin(CGPoint(x: point.x - 6, y: point.y - 6))
                container.addSubview(button)
                XCTAssertTrue(container.hitTest(container.convert(point, to: container.superview)) === button)
            }
            if waitForDeadline, let item = pendingLongPress, !item.isCancelled {
                item.perform()
            }
            let initialWindowOrigin = window.frame.origin
            if moveWindow {
                window.setFrameOrigin(CGPoint(x: initialWindowOrigin.x + 20, y: initialWindowOrigin.y))
            }
            if !coveringRelease { button?.removeFromSuperview() }
            window.cursor = down.locationInWindow
            view.mouseUp(with: event(view, .leftMouseUp, point, flags: releaseModifiers))
            button?.removeFromSuperview()
            if moveWindow { window.setFrameOrigin(initialWindowOrigin) }
            let shouldTap = expectTap ?? !expectLongPress
            XCTAssertEqual(view.runtime.value(of: "taps"), .int(taps + (shouldTap ? 1 : 0)), line: line)
            XCTAssertEqual(view.runtime.value(of: "holds"), .int(holds + (expectLongPress ? 1 : 0)), line: line)
        }

        hold(at: center, actualDelta: CGPoint(x: -2, y: 0), deliverEvent: true, expectLongPress: true)
        let values = [view.value(of: "taps"), view.value(of: "holds")]
        view.removeFromSuperview()
        view = try hostedPage(source.replacingOccurrences(of: #".id("target")"#, with: #".windowPointerPress().id("target")"#))
        container.addSubview(view)
        XCTAssertEqual(view.element(id: "target")?.style.windowPointerPress, true)
        view.runtime.set("taps", values[0] ?? .int(0))
        view.runtime.set("holds", values[1] ?? .int(0))
        view.updateNow()
        hold(at: center, actualDelta: .zero, deliverEvent: false, expectLongPress: true)
        hold(at: center, actualDelta: CGPoint(x: 2, y: 0), deliverEvent: false, expectLongPress: true)
        hold(at: center, actualDelta: CGPoint(x: -2, y: 0), deliverEvent: true, expectLongPress: false)
        hold(at: center, actualDelta: CGPoint(x: 0, y: 2), deliverEvent: true, expectLongPress: true)
        hold(at: center, actualDelta: CGPoint(x: 0, y: -2), deliverEvent: true, expectLongPress: false)
        hold(at: center, actualDelta: CGPoint(x: 3, y: 0), deliverEvent: false, expectLongPress: false)
        hold(at: edge, actualDelta: CGPoint(x: -1.5, y: 0), deliverEvent: true, expectLongPress: false)
        hold(at: nestedEdge, actualDelta: CGPoint(x: 1.5, y: 0), deliverEvent: true, expectLongPress: false)
        hold(at: center, actualDelta: .zero, deliverEvent: false, coveredByNativeButton: true, expectLongPress: false)
        hold(at: center, actualDelta: .zero, deliverEvent: false, coveredByNativeButton: true,
                 coveringRelease: true, waitForDeadline: false, expectLongPress: false, expectTap: false)
        hold(at: center, actualDelta: .zero, deliverEvent: false, coveredByNativeButton: true,
                 coveringRelease: true, expectLongPress: false, expectTap: false)
        hold(at: center, actualDelta: .zero, deliverEvent: false, waitForDeadline: false, moveWindow: true,
                 expectLongPress: false, expectTap: false)
        hold(at: center, actualDelta: .zero, deliverEvent: false, waitForDeadline: false, releaseModifiers: .control,
                 expectLongPress: false, expectTap: false)
    }

    func testWindowPointerPressModifierJudgesTheReleaseByTheWindowHitTest() throws {
        let frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        let window = PointerWindow(frame: frame)
        defer { window.close() }
        let view = try hostedPage(Self.fixture("interaction-window-pointer-press-modifier-judges-the-release-by-the-window-hit-test"))
        let container = layerBackedView()
        container.frame = frame
        window.contentView = container
        container.addSubview(view)
        XCTAssertEqual(view.element(id: "judged")?.style.windowPointerPress, true)
        XCTAssertEqual(view.element(id: "plain")?.style.windowPointerPress, false)

        func click(_ point: CGPoint, covered: Bool) throws {
            let down = event(view, .leftMouseDown, point)
            window.cursor = down.locationInWindow
            view.mouseDown(with: down)
            let cover = covered ? NSButton(frame: CGRect(x: 0, y: 0, width: 12, height: 12)) : nil
            if let cover {
                let local = container.convert(window.cursor, from: nil)
                cover.setFrameOrigin(CGPoint(x: local.x - 6, y: local.y - 6))
                container.addSubview(cover)
            }
            view.mouseUp(with: event(view, .leftMouseUp, point))
            cover?.removeFromSuperview()
        }

        let judged = try XCTUnwrap(view.element(id: "judged"))
        let plain = try XCTUnwrap(view.element(id: "plain"))
        let judgedPoint = CGPoint(x: view.rect(of: judged).midX, y: view.rect(of: judged).midY)
        let plainPoint = CGPoint(x: view.rect(of: plain).midX, y: view.rect(of: plain).midY)
        try click(judgedPoint, covered: false)
        try click(plainPoint, covered: false)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "plainTaps"), .int(1))
        try click(judgedPoint, covered: true)
        try click(plainPoint, covered: true)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "plainTaps"), .int(2))
        window.cursor = .zero
        view.mouseDown(with: event(view, .leftMouseDown, judgedPoint))
        view.mouseUp(with: event(view, .leftMouseUp, judgedPoint))
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(2))
    }

    func testWindowLongPressRejectsInactiveTargetAndChangedWindow() throws {
        let frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        let window = PointerWindow(frame: frame)
        let replacement = keepWindow(frame: frame)
        defer { window.close() }
        let view = try hostedPage(Self.fixture("interaction-window-long-press-rejects-inactive-target-and-changed-window").replacingOccurrences(of: #".id("target")"#, with: #".windowPointerPress().id("target")"#))
        window.contentView = view
        let savedSchedule = LoomPlatformView.scheduleLongPressWork
        var pendingLongPress: DispatchWorkItem?
        LoomPlatformView.scheduleLongPressWork = { _, item in pendingLongPress = item }
        defer { LoomPlatformView.scheduleLongPressWork = savedSchedule }
        let point = CGPoint(x: 20, y: 15)

        let transitions: [() -> Void] = [
            { set(view, "hidden", .bool(true)) },
            { set(view, "disabled", .bool(true)) },
            { view.isHidden = true },
            { window.contentView = nil },
            { replacement.contentView = view },
        ]
        for transition in transitions {
            window.contentView = view
            view.isHidden = false
            view.runtime.set("hidden", .bool(false))
            view.runtime.set("disabled", .bool(false))
            view.updateNow()
            pendingLongPress = nil
            let down = event(view, .leftMouseDown, point)
            window.cursor = down.locationInWindow
            view.mouseDown(with: down)
            transition()
            if let item = pendingLongPress, !item.isCancelled { item.perform() }
            XCTAssertEqual(view.runtime.value(of: "holds"), .int(0))
        }
    }

    func testModalMorphHoldsAndRestoresADrawnRowAfterItsLayoutChanges() throws {
        let reduceMotion = LoomModalMorph.reduceMotion
        LoomModalMorph.reduceMotion = { false }
        defer { LoomModalMorph.reduceMotion = reduceMotion }

        for offset in [30, 900] {
            let view = try shown(openPage(Self.fixture("interaction-modal-morph-holds-and-restores-a-drawn-row-after-its-layout-changes"), width: 300, height: 400))
            let window = try XCTUnwrap(view.window)
            let parent = layerBackedView()
            parent.frame = view.frame
            window.contentView = parent
            parent.addSubview(view)
            view.updateNow()
            let source = { [weak view] in view?.interactionView(id: "row") }
            let hidden = { ["row", "neighbor"].map { view.attachmentLayers(id: $0).map(\.isHidden) } }
            XCTAssertEqual(hidden(), [[false, false], [false, false]])
            XCTAssertEqual(source()?.layer?.cornerRadius, 20)
            let initialFrame = try XCTUnwrap(source()?.frame)

            let release = LoomDocumentModal.hideSource(try XCTUnwrap(source()))
            XCTAssertEqual(hidden(), [[true, true], [false, false]])

            view.runtime.set("offset", .int(offset))
            view.runtime.set("title", .string("Updated balance"))
            view.updateNow()
            XCTAssertTrue(view.concealed["row"] != nil)

            let updatedRow = try XCTUnwrap(view.element(id: "row"))
            let updatedFrame = view.rect(of: updatedRow)
            XCTAssertNotEqual(updatedFrame, initialFrame)
            let remainsVisible = updatedFrame.intersects(view.bounds)
            XCTAssertEqual(remainsVisible, offset == 30)
            if remainsVisible {
                XCTAssertEqual(source()?.frame, updatedFrame)
                XCTAssertEqual(hidden()[0], [true, true])
            } else {
                XCTAssertNil(source())
                XCTAssertTrue(view.proxies["row"]?.superview === view)
            }

            if remainsVisible {
                let target = parent.convert(updatedFrame, from: view), modal = NSRect(x: 60, y: 140, width: 180, height: 120)
                let content = layerBackedView()
                content.frame = modal
                let morph = try XCTUnwrap(LoomModalMorph.start(.init(opening: false, host: parent, liveContent: content, restore: { _ in }, borderWidth: 0,
                                                                     cornerRadius: 12, controlCornerRadius: 20, controlCorners: LoomModalMorph.allCorners,
                                                                     control: target, modal: modal, completion: {})))
                let morphLayer = try XCTUnwrap(parent.subviews.first { $0.layer?.animation(forKey: "modalMorph.position") != nil }?.layer)
                let position = morphLayer.animation(forKey: "modalMorph.position") as? CAKeyframeAnimation
                XCTAssertEqual((position?.values?.last as? NSValue)?.pointValue, NSPoint(
                    x: target.minX + target.width * morphLayer.anchorPoint.x,
                    y: target.minY + target.height * morphLayer.anchorPoint.y
                ))
                morph.cancel()
            }
            release()
            XCTAssertFalse(view.concealed["row"] != nil)

            view.runtime.set("offset", .int(0))
            view.updateNow()
            XCTAssertEqual(source()?.frame, initialFrame)
            XCTAssertEqual(hidden(), [[false, false], [false, false]])
        }
    }

    private final class NonRetinaWindow: NSWindow {
        override var backingScaleFactor: CGFloat { 1 }
    }
}

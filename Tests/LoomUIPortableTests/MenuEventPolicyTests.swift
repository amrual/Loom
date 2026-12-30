import LoomCore
@testable import LoomUI
import XCTest

final class MenuEventPolicyTests: XCTestCase {
    private final class Owner {}

    private func context(_ flags: WritableKeyPath<LoomMenuEventPolicy.Context, Bool>...) -> LoomMenuEventPolicy.Context {
        var context = LoomMenuEventPolicy.Context()
        context.routed = true
        for flag in flags { context[keyPath: flag] = true }
        return context
    }

    func testKeepOpenTokenSelectsLastMatchConsumesOnceAndUsesWeakReference() {
        let first = Owner()
        let second = Owner()
        let third = Owner()
        var token = LoomMenuKeepOpenToken<Owner>()

        token.arm(from: [first, second, third]) { $0 !== third }
        XCTAssertFalse(token.consume(for: first))
        token.arm(from: [third]) { _ in false }
        XCTAssertTrue(token.consume(for: second))
        XCTAssertFalse(token.consume(for: second))

        weak var weakOwner: Owner?
        do {
            let ephemeral = Owner()
            weakOwner = ephemeral
            token.arm(from: [ephemeral]) { _ in true }
        }
        XCTAssertNil(weakOwner)
        XCTAssertFalse(token.consume(for: first))
    }

    func testRouteClickAndHoverMouseDownAndKeyDown() {
        var interacted = false
        let sidePanel = context(\.consumeOutside, \.sidePanel)
        XCTAssertEqual(LoomMenuEventPolicy.route(.leftMouseDown, context: sidePanel, interacted: &interacted), .passThrough)
        XCTAssertFalse(interacted)

        let expandedParent = context(\.blocksParent, \.parentEvent, \.expanded)
        XCTAssertEqual(LoomMenuEventPolicy.route(.keyDown(53), context: expandedParent, interacted: &interacted), .passThrough)
        XCTAssertEqual(LoomMenuEventPolicy.route(.keyDown(36), context: expandedParent, interacted: &interacted), .handleKeyDown(swallowIfUnhandled: true))

        let windowRouted = context(\.windowKeyboard, \.parentEvent)
        XCTAssertEqual(LoomMenuEventPolicy.route(.keyDown(53), context: windowRouted, interacted: &interacted), .passThrough)

        let menuKey = context(\.windowKeyboard, \.inMenu)
        XCTAssertEqual(LoomMenuEventPolicy.route(.keyDown(53), context: menuKey, interacted: &interacted), .handleKeyDown(swallowIfUnhandled: false))

        let inMenuConsume = context(\.consumeOutside, \.inMenu)
        XCTAssertEqual(LoomMenuEventPolicy.route(.leftMouseDown, context: inMenuConsume, interacted: &interacted), .passThrough)
        XCTAssertFalse(interacted)

        let outsideConsume = context(\.consumeOutside, \.parentEvent)
        XCTAssertEqual(LoomMenuEventPolicy.route(.leftMouseDown, context: outsideConsume, interacted: &interacted), .consumeOutsideDrag)
        XCTAssertFalse(interacted)

        let clickParent = context(\.parentEvent)
        XCTAssertEqual(LoomMenuEventPolicy.route(.rightMouseDown, context: clickParent, interacted: &interacted), .closeUnanimated(swallow: false))
        XCTAssertFalse(interacted)
        XCTAssertEqual(LoomMenuEventPolicy.route(.otherMouseDown, context: clickParent, interacted: &interacted), .closeUnanimated(swallow: false))
        XCTAssertFalse(interacted)

        let blockedParent = context(\.blocksParent, \.parentEvent)
        XCTAssertEqual(LoomMenuEventPolicy.route(.otherMouseDown, context: blockedParent, interacted: &interacted), .closeUnanimated(swallow: true))
        XCTAssertFalse(interacted)
        XCTAssertEqual(LoomMenuEventPolicy.route(.rightMouseDown, context: blockedParent, interacted: &interacted), .swallow)
        XCTAssertTrue(interacted)

        interacted = false
        XCTAssertEqual(LoomMenuEventPolicy.route(.leftMouseDown, context: clickParent, interacted: &interacted), .passThrough)
        XCTAssertTrue(interacted)

        interacted = false
        let hoverBlocked = context(\.hover, \.blocksParent, \.parentEvent)
        XCTAssertEqual(LoomMenuEventPolicy.route(.leftMouseDown, context: hoverBlocked, interacted: &interacted), .closeAll(swallow: true))
        XCTAssertFalse(interacted)
    }

    func testRouteMouseUpTopPanelKeepOpenHoverAndMonitor() {
        let owner = Owner()
        var token = LoomMenuKeepOpenToken<Owner>()
        token.arm(from: [owner]) { _ in true }
        var interacted = false

        let topPanel = context(\.inMenu, \.top)
        XCTAssertEqual(
            LoomMenuEventPolicy.route(.leftMouseUp, context: topPanel, interacted: &interacted) { token.consume(for: owner) },
            .passThrough
        )
        XCTAssertEqual(
            LoomMenuEventPolicy.route(.leftMouseUp, context: topPanel, interacted: &interacted) { token.consume(for: owner) },
            .closeAllAsync
        )
        XCTAssertFalse(interacted)

        token.arm(from: [owner]) { _ in true }
        let clickOutside = context(\.parentEvent)
        XCTAssertEqual(
            LoomMenuEventPolicy.route(.rightMouseUp, context: clickOutside, interacted: &interacted) { token.consume(for: owner) },
            .passThrough
        )
        XCTAssertTrue(interacted)
        XCTAssertTrue(token.consume(for: owner))

        token.arm(from: [owner]) { _ in true }
        XCTAssertEqual(
            LoomMenuEventPolicy.route(.leftMouseUp, context: clickOutside, interacted: &interacted) { token.consume(for: owner) },
            .closeAll(swallow: false)
        )
        XCTAssertFalse(token.consume(for: owner))

        let hoverParent = context(\.hover, \.blocksParent, \.parentEvent)
        XCTAssertEqual(LoomMenuEventPolicy.route(.leftMouseUp, context: hoverParent, interacted: &interacted), .swallow)
        XCTAssertEqual(LoomMenuEventPolicy.route(.mouseMoved, context: hoverParent, interacted: &interacted), .checkHover(swallow: true))
        XCTAssertEqual(LoomMenuEventPolicy.route(.mouseMoved, context: context(\.hover, \.inMenu), interacted: &interacted), .passThrough)
        XCTAssertEqual(LoomMenuEventPolicy.route(.mouseMoved, context: clickOutside, interacted: &interacted), .passThrough)
        XCTAssertEqual(LoomMenuEventPolicy.route(.scrollWheel, context: hoverParent, interacted: &interacted), .swallow)
        XCTAssertEqual(LoomMenuEventPolicy.route(.mouseEntered, context: hoverParent, interacted: &interacted), .swallow)
        XCTAssertEqual(LoomMenuEventPolicy.route(.mouseExited, context: clickOutside, interacted: &interacted), .passThrough)
        XCTAssertEqual(LoomMenuEventPolicy.route(.other, context: hoverParent, interacted: &interacted), .passThrough)

        XCTAssertEqual(LoomMenuEventPolicy.outsideClickMonitor(sameButton: false, isDrag: true, isUp: false), .init(swallows: false, removesMonitor: false))
        XCTAssertEqual(LoomMenuEventPolicy.outsideClickMonitor(sameButton: true, isDrag: true, isUp: false), .init(swallows: true, removesMonitor: false))
        XCTAssertEqual(LoomMenuEventPolicy.outsideClickMonitor(sameButton: true, isDrag: false, isUp: true), .init(swallows: true, removesMonitor: true))
        XCTAssertEqual(LoomMenuEventPolicy.outsideClickMonitor(sameButton: true, isDrag: false, isUp: false), .init(swallows: false, removesMonitor: true))
    }
}

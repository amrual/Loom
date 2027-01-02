import AppKit
import XCTest
@testable import LoomCore
import LoomCompiler
@testable import LoomUI

final class ReorderActivityTests: LoomUITestCase {
    private var point = CGPoint.zero
    private var events: [String] = []

    private func press(_ view: LoomMacPageView) {
        point = CGPoint(x: 20, y: 20)
        send(.leftMouseDown, to: view, point, at: 0)
    }

    private func drag(_ view: LoomMacPageView, to y: CGFloat) {
        point.y = y
        send(.leftMouseDragged, to: view, point, at: 0)
        XCTAssertNotNil(rowHole(view))
    }

    private func settle(_ view: LoomMacPageView) {
        _ = view.display.advance(to: Date().timeIntervalSince1970 + 1)
        view.updateNow()
    }

    private static let source = """
        state rows = ["a", "b", "c"]
        VStack(spacing: 0) {
            for row in rows key row {
                Rect().frame(height: 40).fillWidth().background(.accent).id(row).onTap { emit("tap", row) }
            }.onMove { emit("move", from, to) }
        }
        """
    private func view(_ source: String = ReorderActivityTests.source, height: CGFloat = 120) throws -> LoomMacPageView {
        let view = shown(try openPage(source, width: 200, height: height, trust: .app, encoded: true))
        events = []
        view.onEmit = { [weak self] name, args in self?.events.append(name + ":" + args.map(\.text).joined(separator: ",")) }
        return view
    }

    func testIdlePendingCancelAndUnclaimedRelease() throws {
        let view = try view()
        XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
        press(view)
        XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        send(.leftMouseUp, to: view, point, at: 0)
        XCTAssertEqual(events, ["tap:a"])
        XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
        press(view)
        XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        view.dropPress()
        XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
    }

    func testARowDragsWhenPointerLockDeclinesItsPress() throws {
        for look in [true, false] {
            let source = Self.source.replacingOccurrences(of: ".id(row)", with: #".id(row).onPress { if pressed { emit("began") } else { emit("ended") } }"#)
            let view = try view(look ? source.replacingOccurrences(of: "\n}", with: "\n    Rect().frame(height: 40).onLook { emit(\"look\") }\n}") : source, height: 160)
            view.window?.orderFrontRegardless()
            NSApplication.shared.sendEvent(event(view, .leftMouseDown, CGPoint(x: 20, y: 20)))
            XCTAssertNotNil(view.windowPress)
            XCTAssertEqual(events, ["began:"])
            NSApplication.shared.sendEvent(event(view, .leftMouseDragged, CGPoint(x: 20, y: 85)))
            XCTAssertEqual(rowHole(view), 2)
            NSApplication.shared.sendEvent(event(view, .leftMouseUp, CGPoint(x: 20, y: 85)))
            settle(view)
            XCTAssertEqual(events, ["began:", "ended:", "move:0,2"])
        }
    }

    func testActiveAndLandingRemainOwnedUntilCompletion() throws {
        let view = try view()
        press(view)
        drag(view, to: 70)
        XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        drag(view, to: 85)
        send(.leftMouseUp, to: view, point, at: 0)
        XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        XCTAssertFalse(view.windowPress != nil)
        settle(view)
        XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
        XCTAssertEqual(events, ["move:0,2"])
    }

    func testContextRefreshRevertsAHeldDragAndCommitsAReleasedDrop() throws {
        let view = try view()
        var found: Element?
        view.tree.forEachDescendant { if found == nil, $0.kind == .forEach { found = $0 } }
        let list = try XCTUnwrap(found)
        let context = LoomUIContext(theme: .dark, localize: { $0 })
        dragFirstRowDown(view, to: 85)
        view.update(context: context)
        XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
        XCTAssertEqual(list.children.map { $0.key.text }, ["a", "b", "c"])
        XCTAssertEqual(events, [])
        view.updateNow()
        dragFirstRowDown(view, to: 85)
        send(.leftMouseUp, to: view, point, at: 0)
        XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        XCTAssertEqual(events, [])
        view.update(context: context)
        XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
        XCTAssertEqual(events, ["move:0,2"])
    }

    func testBecomingBusyCancelsAStartedDrag() throws {
        let view = try view("state pending = false\n" + Self.source + ".busy(pending)")
        for dragging in [false, true] {
            view.runtime.set("pending", .bool(false))
            view.updateNow()
            press(view)
            if dragging { drag(view, to: 70) }
            view.runtime.set("pending", .bool(true))
            view.updateNow()
            XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
            send(.leftMouseUp, to: view, point, at: 0)
        }
        XCTAssertEqual(events, [])
    }

    func testARowThatShowsNothingDoesNotStopADrag() throws {
        let source = """
        state rows = ["a", "x", "b", "c"]
        VStack(spacing: 0) {
            for row in rows key row {
                if row != "x" { Rect().frame(height: 40).fillWidth().background(.accent).id(row) }
            }.onMove { emit("move", from, to) }
        }
        """
        let view = try view(source)
        dragFirstRowDown(view)
        send(.leftMouseUp, to: view, point, at: 0)
        view.update(context: LoomUIContext(theme: .dark, localize: { $0 }))
        XCTAssertEqual(events, ["move:0,3"])
    }

    func testRemovingActiveRowClearsActivity() throws {
        let view = try view()
        press(view)
        drag(view, to: 70)
        XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        view.runtime.set("rows", .list([.string("z")]))
        view.updateNow()
        XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
    }

    func testInsertingARowAboveADraggedRowCancelsTheDrag() throws {
        let view = try view()
        press(view)
        drag(view, to: 70)
        drag(view, to: 65)
        view.runtime.set("rows", .list([.string("x"), .string("a"), .string("b"), .string("c")]))
        view.updateNow()
        XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
        send(.leftMouseUp, to: view, point, at: 0)
        XCTAssertEqual(events, [])
    }

    private func dragFirstRowDown(_ view: LoomMacPageView, to y: CGFloat = 100) {
        press(view)
        drag(view, to: 70)
        drag(view, to: y)
    }

    func testNativeLandingCompletionClearsActivity() throws {
        let view = try view()
        dragFirstRowDown(view, to: 85)
        send(.leftMouseUp, to: view, point, at: 0)
        XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        let ended = expectation(description: "native landing completed")
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) {
            CATransaction.flush()
            ended.fulfill()
        }
        wait(for: [ended], timeout: 3)
        XCTAssertEqual(view.session.handle?.motion.map { $0.flags & 32 != 0 }, false)
        XCTAssertEqual(events, ["move:0,2"])
    }
}

func rowHole(_ view: LoomMacPageView) -> Int? {
    view.updateNow()
    var row = view.session.handle?.observe([.string("rowHole")])
    return row?.count()
}

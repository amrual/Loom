import AppKit
import LoomCompiler
import XCTest
@testable import LoomUI

final class MenuPointerRowsTests: XCTestCase {
    private func show(_ menu: LoomMenuPresenter, in window: RetinaTestWindow, source: NSObject? = nil) throws {
        if let source {
            menu.rootSource = source
            menu.onLevel = { [weak menu] _, _ in
                menu?.windows.first?.alphaValue = 0
                menu?.windows.first?.ignoresMouseEvents = true
            }
        }
        let click = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        menu.show(event: click, from: try XCTUnwrap(window.contentView))
    }

    func testRefreshingMenuRowsCancelsPendingHoverAndShortcut() throws {
        let doc = try LoomCompiler.compile("state items = []\nstate selected = -1\nText(\"Row\")")
        let window = RetinaTestWindow(frame: NSRect(x: 100, y: 100, width: 300, height: 300))
        defer { window.close() }
        let source = NSObject()
        let copy = LoomMenuEntry(title: "Copy", key: "⌘C", hovers: true)
        let other = LoomMenuEntry(title: "Archive", hovers: true)
        let menu = LoomMenuPresenter(entries: [LoomMenuEntry(title: "First", key: "⌘C"), copy], style: .init(backdrop: .veil, dark: false, fill: CGColor(gray: 1, alpha: 1))) { items in
            openPage(document: doc, initialState: ["items": items], frame: NSRect(x: 0, y: 0, width: 180, height: 50))
        }
        var actions: [String] = []
        let picked = expectation(description: "Fresh shortcut")
        menu.onPick = { [weak menu] _ in
            actions.append(menu?.pickedRow?.entry.title ?? "")
            picked.fulfill()
        }
        try show(menu, in: window, source: source)
        defer { menu.close() }
        let level = try XCTUnwrap(menu.levels.first)
        menu.invokeKeyEquivalent("⌘C")
        XCTAssertEqual(level.selected, 1)
        menu.update(source: source, entries: [copy, other])
        RunLoop.current.run(until: Date().addingTimeInterval(0.05))
        XCTAssertTrue(actions.isEmpty)
        menu.invokeKeyEquivalent("⌘C")
        wait(for: [picked], timeout: 1)
        XCTAssertEqual(actions, ["Copy"])
    }

    func testSpaceStaysInTheOpenMenuAndContinuesTypeSelect() throws {
        let doc = try LoomCompiler.compile("state items = []\nstate selected = -1\nText(\"Row\")")
        let window = RetinaTestWindow(frame: NSRect(x: 100, y: 100, width: 300, height: 300))
        defer { window.close() }
        let menu = LoomMenuPresenter(entries: [LoomMenuEntry(title: "New Window"), LoomMenuEntry(title: "New Folder")], style: .init(backdrop: .veil, dark: false, fill: CGColor(gray: 1, alpha: 1))) { items in
            openPage(document: doc, initialState: ["items": items], frame: NSRect(x: 0, y: 0, width: 180, height: 50))
        }
        try show(menu, in: window)
        defer { menu.close() }
        func press(_ characters: String, _ code: UInt16) throws -> Bool {
            menu.handleKeyDown(try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                context: nil, characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code)))
        }
        XCTAssertTrue(try press(" ", 49))
        for (characters, code): (String, UInt16) in [("n", 45), ("e", 14), ("w", 13), (" ", 49), ("f", 3)] {
            XCTAssertTrue(try press(characters, code))
        }
        XCTAssertEqual(menu.levels.first?.selected, 1)
    }

    func testRefreshingMenuRowsDoesNotHandASubmenuToAnotherRow() throws {
        let doc = try LoomCompiler.compile("""
        state items = []
        state selected = -1
        VStack(spacing: 0) {
            Text("First").frame(width: 120, height: 30).id("menu.0")
            Text("Second").frame(width: 120, height: 30).id("menu.1")
        }
        """)
        let window = RetinaTestWindow(frame: NSRect(x: 100, y: 100, width: 300, height: 300))
        defer { window.close() }
        let source = NSObject()
        var finish: (([LoomMenuEntry]) -> Void)?
        let move = LoomMenuEntry(title: "Move", submenu: [LoomMenuEntry(title: "Work")])
        let mute = LoomMenuEntry(title: "Mute", submenu: [LoomMenuEntry(title: "1 hour")])
        let folders = LoomMenuEntry(title: "Folders", loadSubmenu: { finish = $0 })
        let menu = LoomMenuPresenter(entries: [move, mute], style: .init(backdrop: .veil, dark: false, fill: CGColor(gray: 1, alpha: 1))) { items in
            openPage(document: doc, initialState: ["items": items], frame: NSRect(x: 0, y: 0, width: 180, height: 60))
        }
        try show(menu, in: window, source: source)
        defer { menu.close() }
        let level = try XCTUnwrap(menu.levels.first)
        menu.presentSubmenu(from: level, row: 0)
        XCTAssertEqual(menu.levels.count, 2)
        menu.update(source: source, entries: [move, mute])
        XCTAssertEqual(menu.levels.count, 2)
        menu.update(source: source, entries: [mute, move])
        XCTAssertEqual(menu.levels.count, 1)

        menu.update(source: source, entries: [folders, mute])
        menu.presentSubmenu(from: level, row: 0)
        menu.update(source: source, entries: [LoomMenuEntry(title: "Copy"), folders])
        try XCTUnwrap(finish)([LoomMenuEntry(title: "Archive")])
        XCTAssertTrue(level.entries[0].submenu.isEmpty)
        XCTAssertEqual(menu.levels.count, 1)

        func activate(_ row: Int) {
            menu.select(level, row)
            menu.activate(level, row: row, byMouse: false)
        }
        menu.update(source: source, entries: [LoomMenuEntry(title: "Teams", loadSubmenu: { _ in }), folders])
        activate(1)
        let earlier = try XCTUnwrap(finish)
        finish = nil
        activate(0)
        activate(1)
        let complete = try XCTUnwrap(finish)
        earlier([LoomMenuEntry(title: "Old")])
        XCTAssertTrue(level.entries[1].submenu.isEmpty)
        XCTAssertEqual(menu.levels.count, 1)
        complete([LoomMenuEntry(title: "Work")])
        XCTAssertNil(level.entries[1].loadSubmenu)
        XCTAssertEqual(menu.levels.last?.parentRow, 1)
        complete([LoomMenuEntry(title: "Archive")])
        XCTAssertEqual(level.entries[1].submenu.first?.title, "Work")
    }
}

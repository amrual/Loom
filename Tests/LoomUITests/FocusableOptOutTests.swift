import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class FocusableOptOutTests: LoomUITestCase {
    private func makeView(_ body: String) throws -> LoomMacPageView {
        return shown(try openPage("""
        state text = ""
        \(body)
        """, width: 400, height: 300, encoded: true))
    }

    private func tab(_ view: LoomMacPageView) { XCTAssertTrue(view.automationKey("tab")) }

    func testAScreenReaderHearsAndPressesTheFocusedControlInsideARow() throws {
        let view = try makeView("""
        state log = []
        state on = true
        VStack {
            HStack {
                Text("Anna")
                Button("Accept") { log = log + ["accept"] }.id("accept")
                Text("Decline").onTap { log = log + ["decline"] }
                Toggle(isOn: $on)
                Image("probe").onTap { log = log + ["image"] }
                Text("Hidden").accessibility(role: "none").onTap { }
            }.onTap { log = log + ["row"] }
            Button("Last") { }
        }
        """)
        func rows() -> [LoomAccessibilityElement] { view.accessibilityChildren()?.compactMap { $0 as? LoomAccessibilityElement } ?? [] }
        func heard() throws -> LoomAccessibilityElement {
            tab(view)
            return try XCTUnwrap(view.accessibilityFocusedUIElement as? LoomAccessibilityElement)
        }
        let row = try XCTUnwrap(rows().first)
        XCTAssertEqual(rows().map { $0.accessibilityLabel() }, ["Anna, Accept, Decline", "Last"])
        XCTAssertTrue(try heard() === row)
        XCTAssertNil(row.accessibilityChildren())
        for (label, role) in [("Accept", NSAccessibility.Role.button), ("Decline", .button), ("Anna, Accept, Decline", .checkBox), ("", .button)] {
            let control = try heard()
            XCTAssertEqual(control.accessibilityLabel(), label)
            XCTAssertEqual(control.accessibilityRole(), role)
            XCTAssertTrue(control.accessibilityParent() as AnyObject? === row)
            XCTAssertEqual(row.accessibilityChildren()?.count, 1)
            XCTAssertTrue(row.accessibilityChildren()?.first as AnyObject? === control)
            XCTAssertTrue(view.accessibilityFocusedUIElement as AnyObject? === control)
            XCTAssertFalse(control.accessibilityFrame().isEmpty)
            XCTAssertTrue(control.accessibilityPerformPress())
            view.updateNow()
            XCTAssertEqual(rows().map { $0.accessibilityLabel() }, ["Anna, Accept, Decline", "Last"])
        }
        XCTAssertEqual(view.runtime.value(of: "log")?.asList?.compactMap(\.asString), ["accept", "decline", "image"])
        XCTAssertEqual(view.runtime.value(of: "on"), .bool(false))
        XCTAssertEqual(try heard().accessibilityLabel(), "Last")
        XCTAssertNil(row.accessibilityChildren())
        XCTAssertTrue(try heard() === row)
        XCTAssertNil(row.accessibilityChildren())
    }

    func testAScreenReaderIsToldAboutEachFocusChange() throws {
        let view = try makeView("""
        VStack {
            HStack { Text("Anna"); Button("Accept") { }.id("accept") }.onTap { }
            Button("Last") { }
        }
        """)
        view.window?.makeFirstResponder(view)
        tab(view)
        XCTAssertEqual(view.spokenParts.values.first { $0.rustItem?.focused == true }?.accessibilityLabel(), LoomMacPageView.readsSensitive() ? "Anna" : nil)
        view.send([.int(16), .int(-1)])
        _ = view.accessibilityChildren()
        let told = try (0..<4).map { _ in
            tab(view)
            return try XCTUnwrap(view.accessibilityFocusedUIElement as? LoomAccessibilityElement).accessibilityLabel()
        }
        XCTAssertEqual(told, ["Anna", "Accept", "Last", "Anna"])
        let current = try XCTUnwrap(view.accessibilityFocusedUIElement as? LoomAccessibilityElement)
        current.setAccessibilityFocused(true)
        XCTAssertTrue(view.accessibilityFocusedUIElement as? LoomAccessibilityElement === current)
    }

    func testFocusChangesNameTheRowsThatScrollingCreated() throws {
        let view = try makeView("""
        ScrollView {
            List(spacing: 0) {
                for i in range(100) key i {
                    HStack { Text("Row \\(i)"); Button("Open \\(i)") { } }.frame(height: 40).onTap { }
                }
            }
        }
        """)
        view.window?.makeFirstResponder(view)
        _ = view.accessibilityChildren()
        let told = try (0..<30).map { _ in
            tab(view)
            return try XCTUnwrap(view.accessibilityFocusedUIElement as? LoomAccessibilityElement).accessibilityLabel()
        }
        XCTAssertEqual(told, (0..<15).flatMap { ["Row \($0)", "Open \($0)"] })
    }

    func testEnteringAFieldInsideARowIsNotAnnouncedAsTheRow() throws {
        let view = try makeView("""
        HStack { Text("Anna"); Button("Accept") { }; TextField("Note", text: $text) }.onTap { }
        """)
        view.window?.makeFirstResponder(view)
        _ = view.accessibilityChildren()
        let told = try (0..<2).map { _ in
            tab(view)
            return try XCTUnwrap(view.accessibilityFocusedUIElement as? LoomAccessibilityElement).accessibilityLabel()
        }
        tab(view)
        XCTAssertEqual((view.accessibilityFocusedUIElement as? LoomAccessibilityElement)?.accessibilityRole(), .textField)
        XCTAssertTrue(view.window?.firstResponder === view && view.isEditable)
        XCTAssertEqual(told, ["Anna", "Accept"])
    }
}

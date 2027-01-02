import AppKit
import LoomCompiler
import XCTest
@testable import LoomUI

extension LoomMacPageView {
    func accessibilityChildrenThroughScrollAreas() -> [Any] {
        func flatten(_ items: [Any]) -> [Any] {
            items.flatMap { item -> [Any] in
                if let area = item as? LoomAccessibilityElement, area.accessibilityRole() == .scrollArea { return flatten(area.accessibilityChildren() ?? []) }
                return [item]
            }
        }
        return flatten(accessibilityChildren() ?? [])
    }
}

final class AccessibilityScrollAreaTests: XCTestCase {
    func testHorizontalScrollAreaPagesWithoutMovingTheOuterScroll() throws {
        let doc = try LoomCompiler.compile("""
        state wide = true
        ScrollView {
            VStack(spacing: 0) {
                ScrollView(.horizontal) {
                    if wide { Rect().frame(width: 720, height: 50) }
                    Button("Browse") {}.frame(width: 100, height: 50)
                }.frame(width: 240, height: 50).id("strip")
                Rect().frame(height: 800)
            }
        }.id("outer")
        """)
        let frame = NSRect(x: 0, y: 0, width: 240, height: 180)
        let window = makeWindow(frame: frame, deferred: true)
        defer { window.close() }
        let view = openPage(document: doc, frame: frame)
        window.contentView = view
        view.updateNow()

        let outer = try XCTUnwrap(view.element(id: "outer")).style.id
        let strip = try XCTUnwrap(view.element(id: "strip")).style.id
        let outerArea = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
        let pageUp = NSAccessibility.Action(rawValue: "AXScrollUpByPage")
        let pageDown = NSAccessibility.Action(rawValue: "AXScrollDownByPage")
        XCTAssertEqual(outerArea.accessibilityActionNames(), [pageUp, pageDown])
        outerArea.accessibilityPerformAction(pageDown)
        XCTAssertEqual(try XCTUnwrap(view.scrollView(outer)).scrollOffset.y, 156)
        outerArea.accessibilityPerformAction(pageUp)
        XCTAssertEqual(try XCTUnwrap(view.scrollView(outer)).scrollOffset.y, 0)
        let area = try XCTUnwrap(outerArea.accessibilityChildren()?.first as? LoomAccessibilityElement)
        let left = NSAccessibility.Action(rawValue: "AXScrollLeftByPage")
        let right = NSAccessibility.Action(rawValue: "AXScrollRightByPage")
        XCTAssertEqual(area.accessibilityRole(), .scrollArea)
        XCTAssertNil(area.accessibilityLabel())
        XCTAssertNil(outerArea.accessibilityLabel())
        XCTAssertEqual(area.accessibilityActionNames(), [left, right])
        XCTAssertEqual(area.accessibilityValue() as? Double, 0)
        XCTAssertEqual((area.accessibilityChildren()?.first as? LoomAccessibilityElement)?.accessibilityLabel(), "Browse")
        area.accessibilityPerformAction(right)
        XCTAssertEqual(try XCTUnwrap(view.scrollView(strip)).scrollOffset.x, 216)
        XCTAssertEqual(try XCTUnwrap(view.scrollView(outer)).scrollOffset.y, 0)
        XCTAssertEqual(area.accessibilityValue() as? Double, 216.0 / 580.0)
        area.accessibilityPerformAction(right)
        area.accessibilityPerformAction(right)
        XCTAssertEqual(try XCTUnwrap(view.scrollView(strip)).scrollOffset.x, 580)
        XCTAssertEqual(area.accessibilityValue() as? Double, 1)
        area.accessibilityPerformAction(left)
        XCTAssertEqual(try XCTUnwrap(view.scrollView(strip)).scrollOffset.x, 364)

        view.runtime.set("wide", .bool(false))
        view.updateNow()
        let child = try XCTUnwrap((view.accessibilityChildren()?.first as? LoomAccessibilityElement)?.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertEqual(child.accessibilityRole(), .button)
        XCTAssertEqual(child.accessibilityLabel(), "Browse")
    }

    func testExplicitRoleReplacesAnAutomaticScrollArea() throws {
        let doc = try LoomCompiler.compile("""
        state kind = ""
        ScrollView(.horizontal) {
            Button("Browse") {}.frame(width: 400, height: 50)
        }.frame(width: 200, height: 50).accessibility("Reactions", role: kind)
        """)
        let frame = NSRect(x: 0, y: 0, width: 200, height: 50)
        let window = makeWindow(frame: frame, deferred: true)
        defer { window.close() }
        let view = openPage(document: doc, frame: frame)
        window.contentView = view
        view.updateNow()
        let area = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertEqual(area.accessibilityRole(), .scrollArea)
        let identity = try XCTUnwrap(area.rustItem?.identity)
        view.runtime.set("kind", .string("groupWithChildren"))
        view.updateNow()
        let group = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertEqual(try XCTUnwrap(group.rustItem?.identity), identity)
        XCTAssertEqual(group.accessibilityRole(), .group)
        XCTAssertTrue(group.accessibilityActionNames().isEmpty)
        XCTAssertEqual((group.accessibilityChildren()?.first as? LoomAccessibilityElement)?.accessibilityLabel(), "Browse")
        view.runtime.set("kind", .string(""))
        view.updateNow()
        let restored = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertEqual(restored.accessibilityRole(), .scrollArea)
    }

    func testScrollAreaKeepsAnExplicitLabel() throws {
        let doc = try LoomCompiler.compile("""
        ScrollView(.horizontal) {
            Button("Browse") {}.frame(width: 400, height: 50)
        }.frame(width: 200, height: 50).accessibility("Reactions")
        """)
        let frame = NSRect(x: 0, y: 0, width: 200, height: 50)
        let window = makeWindow(frame: frame, deferred: true)
        defer { window.close() }
        let view = openPage(document: doc, frame: frame)
        window.contentView = view
        view.updateNow()
        let area = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertEqual(area.accessibilityRole(), .scrollArea)
        XCTAssertEqual(area.accessibilityLabel(), "Reactions")
        XCTAssertEqual((area.accessibilityChildren()?.first as? LoomAccessibilityElement)?.accessibilityLabel(), "Browse")
    }
}

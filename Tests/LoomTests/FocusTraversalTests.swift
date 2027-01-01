import LoomCompiler
@testable import LoomCore
import LoomGeometry
import XCTest

final class FocusTraversalTests: XCTestCase {
    private let size = CGSize(width: 300, height: 200)

    private func session(_ source: String) throws -> LoomLayoutSession {
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: FixedMeasurer())
        _ = session.layout(in: size)
        return session
    }

    private func button(in root: Element) -> Element? {
        root.kind == .button ? root : root.children.lazy.compactMap { self.button(in: $0) }.first
    }

    func testPagerUsesTheSelectedPageEvenThroughARepeatingGroup() throws {
        let session = try session("""
        state page = 0
        VStack {
            TextField("Before").id("before")
            Pager(selection: $page) {
                for i in range(2) { VStack { TextField("Edit").id("field\\(i)") } }
            }.frame(height: 80)
            Button("After") {}.id("after")
        }
        """)
        let runtime = session.runtime
        let field = try XCTUnwrap(runtime.root.descendant(id: "field0"))
        XCTAssertTrue(LoomFocusTraversal.isVisible(field, in: runtime))
        runtime.set("page", .int(1))
        _ = session.layout(in: size)
        XCTAssertFalse(LoomFocusTraversal.isVisible(field, in: runtime))
    }

    func testFocusedFieldUsesItsOwnIdOrTheNearestNamedAncestor() throws {
        let session = try session("""
        VStack {
            VStack {
                TextField("First")
                TextField("Second").id("input")
            }.id("group")
        }.id("outer")
        """)
        let fields = try XCTUnwrap(session.runtime.root.descendant(id: "group")).children
        XCTAssertEqual(fields.map { LoomFocusTraversal.fieldId($0) }, ["group", "input"])
    }

    func testAlternativeSelectionTracksVisibility() throws {
        let session = try session("""
        ViewThatFits {
            VStack { TextField("Wide").id("wide") }.frame(minWidth: 500)
            VStack { TextField("Narrow").id("narrow") }
        }
        """)
        let runtime = session.runtime
        let narrow = try XCTUnwrap(runtime.root.descendant(id: "narrow"))
        XCTAssertTrue(LoomFocusTraversal.isVisible(narrow, in: runtime))
        _ = session.layout(in: CGSize(width: 600, height: 200))
        XCTAssertFalse(LoomFocusTraversal.isVisible(narrow, in: runtime))
    }

    func testRevealUsesTheUpdatedInnerOffsetBeforeScrollingTheParent() throws {
        let session = try session("""
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(height: 220)
                ScrollView {
                    VStack(spacing: 0) {
                        Rect().frame(height: 160)
                        Button("Nested") {}.frame(height: 32)
                        Rect().frame(height: 160)
                    }.fillWidth()
                }.frame(height: 96).id("inner")
                Rect().frame(height: 400)
            }.fillWidth()
        }.id("outer")
        """)
        let runtime = session.runtime
        let button = try XCTUnwrap(button(in: runtime.root))
        XCTAssertFalse(LoomFocusTraversal.absoluteFrame(runtime.root).intersects(LoomFocusTraversal.absoluteFrame(button)))
        var moved: [String] = []
        LoomFocusTraversal.reveal(button) { parent, delta in
            moved.append(parent.style.id)
            parent.scrollOffset.y += delta
        }
        XCTAssertEqual(moved, ["inner", "outer"])
        XCTAssertEqual(LoomFocusTraversal.absoluteFrame(button).maxY, LoomFocusTraversal.absoluteFrame(runtime.root).maxY - 8)
    }
}

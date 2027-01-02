import Foundation
import CLoomBridge
import XCTest
import LoomCompiler
@testable import LoomCore

final class UsedModifiersTests: XCTestCase {
    private static let source = """
    state rows = [1, 2, 3]
    state n = 1
    List {
        for r in rows key r {
            Text("\\(r)").sticky(true)
            HStack {
                Text("\\(n)").contentTransition("numeric")
                Image("a").crossfade(0.2)
                VStack { Text("x") }.contentTransition("fade").opacity(0.5)
            }.zIndex(1).padding(4)
        }
    }
    """

    func testAPageSaysWhichModifiersItUses() throws {
        let document = try LoomCompiler.compile(Self.source)
        for key in [PropKey.sticky, .contentTransition, .crossfade, .zIndex, .opacity, .padding, .text] { XCTAssertTrue(document.uses(key), "\(key)") }
        for key in [PropKey.blend, .mask, .cube, .animation, .tooltip, .secure] { XCTAssertFalse(document.uses(key), "\(key)") }
        XCTAssertTrue(document.uses(.blend, .zIndex))
        XCTAssertFalse(document.uses(.blend, .mask))
        XCTAssertFalse(document.uses())
        let moving = try LoomCompiler.compile("""
        state on = false
        VStack { Text("a").animation(on) Text("b").matchedGeometry("m") Rect().cube() Rect().pointerTransform() Text("c") Image("d").speed(2) }
        """)
        for (fact, count) in [(LOOM_NODE_ANIMATES, 2), (LOOM_NODE_MATCHES_GEOMETRY, 1), (LOOM_NODE_TIMED, 1), (LOOM_NODE_CUBE, 1), (LOOM_NODE_TILTS, 1)] {
            XCTAssertEqual(moving.nodes(flagged: fact).count, count)
            XCTAssertTrue(document.nodes(flagged: fact).isEmpty)
        }
    }

    func testViewsOfOneDocumentGetTheSameAnswers() throws {
        let document = try LoomCompiler.compile(Self.source)
        let copy = document
        for _ in 0..<3 {
            XCTAssertFalse(document.hasRowPins)
            XCTAssertFalse(copy.hasFlightTargets)
            XCTAssertEqual(document.nodes(flagged: LOOM_NODE_SWAPS_CONTENT).count, 1)
            XCTAssertTrue(copy.uses(.sticky))
        }
    }

    func testAppearanceHandlersComeFromTheSharedWalk() throws {
        for (modifier, expected) in [("onAppear { n = 1 }", true), ("onDisappear { n = 1 }", true), ("onTap { n = 1 }", false)] {
            let document = try LoomCompiler.compile("state n = 0\nVStack { Text(\"a\").\(modifier) }")
            for _ in 0..<3 { XCTAssertEqual(document.hasAppearanceHandlers, expected, modifier) }
            XCTAssertFalse(document.hasRowPins)
        }
    }

    func testViewsOnSeveralThreadsGetTheSameAnswers() throws {
        let expected = try LoomCompiler.compile(Self.source)
        let nodes = expected.nodes(flagged: LOOM_NODE_SWAPS_CONTENT), animated = expected.nodes(flagged: LOOM_NODE_ANIMATES)
        for _ in 0..<20 {
            let document = try LoomCompiler.compile(Self.source), lock = NSLock()
            var wrong = 0
            DispatchQueue.concurrentPerform(iterations: 32) { _ in
                let right = document.uses(.sticky) && !document.uses(.mask) && document.nodes(flagged: LOOM_NODE_SWAPS_CONTENT) == nodes && document.nodes(flagged: LOOM_NODE_ANIMATES) == animated
                if !right { lock.lock(); wrong += 1; lock.unlock() }
            }
            XCTAssertEqual(wrong, 0)
        }
    }

    private static let handled = """
    state rows = [1, 2, 3]
    state shown = 0
    component Cell(title) {
        VStack {
            Text(title).tooltip("whole title")
            Rect().onAppear { shown = shown + 1 }
        }
    }
    VStack {
        List { for r in rows key r { Cell(title: "\\(r)") } }
        List { for r in rows key r { Text("\\(r)") } }
        List { for r in rows key r { if r > 1 { HStack { Text("\\(r)").onDisappear { shown = shown - 1 } } } } }
    }
    """

    func testTooltipAnswersComeFromTheSource() throws {
        let document = try LoomCompiler.compile(Self.handled), tooltips = document.nodes(flagged: LOOM_NODE_HOLDS_TOOLTIP)
        XCTAssertTrue(tooltips.contains(document.root))
        XCTAssertLessThan(tooltips.count, document.nodeCount)
        XCTAssertEqual(try Document(data: document.encoded()).nodes(flagged: LOOM_NODE_HOLDS_TOOLTIP), tooltips)
        XCTAssertTrue(try LoomCompiler.compile(Self.source).nodes(flagged: LOOM_NODE_HOLDS_TOOLTIP).isEmpty)
    }

    func testNoAnswerWaitsForAnother() throws {
        let questions: [(Document) -> Void] = [{ _ = $0.nodes(flagged: LOOM_NODE_HOLDS_TOOLTIP) }, { _ = $0.hasAppearanceHandlers }, { _ = $0.uses(.tooltip) }]
        for question in questions {
            let document = try LoomCompiler.compile(Self.handled), answered = expectation(description: "answered")
            DispatchQueue.global().async {
                question(document)
                answered.fulfill()
            }
            wait(for: [answered], timeout: 10)
        }
    }

    func testTooltipAnswersAgreeOnSeveralThreads() throws {
        let expected = try LoomCompiler.compile(Self.handled)
        let tooltips = expected.nodes(flagged: LOOM_NODE_HOLDS_TOOLTIP)
        for _ in 0..<20 {
            let document = try LoomCompiler.compile(Self.handled), lock = NSLock()
            var wrong = 0
            DispatchQueue.concurrentPerform(iterations: 32) { _ in
                let right = document.nodes(flagged: LOOM_NODE_HOLDS_TOOLTIP) == tooltips
                if !right { lock.lock(); wrong += 1; lock.unlock() }
            }
            XCTAssertEqual(wrong, 0)
        }
    }
}

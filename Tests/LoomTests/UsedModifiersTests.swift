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

    private func walkedKeys(_ document: Document) -> Set<PropKey> {
        Set(document.nodes.flatMap { $0.props.map(\.key) })
    }

    func testEveryModifierHasTheAnswerOfAWalkOverTheNodes() throws {
        let document = try LoomCompiler.compile(Self.source)
        let walked = walkedKeys(document)
        XCTAssertTrue(walked.isSuperset(of: [.sticky, .contentTransition, .crossfade, .zIndex, .opacity]))
        for key in PropKey.allCases {
            XCTAssertEqual(document.uses(key), walked.contains(key), "\(key)")
        }
        let flagged: [(Int, [PropKey])] = [(LOOM_NODE_ANIMATES, [.animation, .colorAnimation, .keyframes, .matchedGeometry]), (LOOM_NODE_MATCHES_GEOMETRY, [.matchedGeometry]),
                                           (LOOM_NODE_TIMED, [.speed, .timeOffset, .beginTime]), (LOOM_NODE_CUBE, [.cube]), (LOOM_NODE_TILTS, [.pointerTransform])]
        for (fact, keys) in flagged {
            let expected = document.nodes.indices.filter { index in keys.contains { document.nodes[index].prop($0) != nil } }
            XCTAssertEqual(document.nodes(flagged: fact), Set(expected.map(Int32.init)), "\(keys)")
        }
        XCTAssertTrue(document.uses(.blend, .zIndex))
        XCTAssertFalse(document.uses(.blend, .mask))
        XCTAssertFalse(document.uses())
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

    func testAChangedDocumentAnswersForItsOwnNodes() throws {
        let old = try LoomCompiler.compile(Self.source)
        XCTAssertFalse(old.uses(.blend))
        XCTAssertEqual(old.nodes(flagged: LOOM_NODE_SWAPS_CONTENT).count, 1)
        var edited = old
        let box = try XCTUnwrap(edited.nodes.firstIndex { $0.prop(.contentTransition) != nil && $0.kind == .vstack })
        edited.nodes[box].props = edited.nodes[box].props.filter { $0.key != .contentTransition }
        let blend = try LoomCompiler.compile("Rect().blend(\"multiply\")")
        edited.nodes[box].props += try XCTUnwrap(blend.nodes.first { $0.prop(.blend) != nil }).props.filter { $0.key == .blend }
        XCTAssertTrue(edited.uses(.blend))
        XCTAssertEqual(edited.nodes(flagged: LOOM_NODE_SWAPS_CONTENT).count, 0)
        XCTAssertFalse(old.uses(.blend))
        XCTAssertEqual(old.nodes(flagged: LOOM_NODE_SWAPS_CONTENT).count, 1)
        let decoded = try Document(data: edited.encoded())
        XCTAssertEqual(walkedKeys(decoded), Set(PropKey.allCases.filter { decoded.uses($0) }))
    }

    func testADocumentBuiltInCodeNeverKeepsAnOldAnswer() throws {
        let cube = try XCTUnwrap(LoomCompiler.compile("Rect().cube()").nodes.first { $0.prop(.cube) != nil })
        var document = Document(nodes: [Node(kind: .spacer)])
        XCTAssertFalse(document.uses(.cube))
        document.nodes.append(cube)
        XCTAssertTrue(document.uses(.cube))
        XCTAssertEqual(document.nodes(flagged: LOOM_NODE_CUBE), [1])
        document.nodes[1].props.removeAll()
        XCTAssertFalse(document.uses(.cube))
        document.nodes = [cube]
        XCTAssertEqual(document.nodes(flagged: LOOM_NODE_CUBE), [0])
        document.nodes.removeAll()
        XCTAssertFalse(document.uses(.cube))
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

    private func walked(_ document: Document, from start: Int32, _ keys: Set<PropKey>) -> Bool {
        var visited = Set<Int32>()
        func visit(_ index: Int32) -> Bool {
            guard document.nodes.indices.contains(Int(index)), visited.insert(index).inserted else { return false }
            let node = document.nodes[Int(index)]
            return node.props.contains { keys.contains($0.key) } || node.children.contains(where: visit)
        }
        return visit(start)
    }

    private func assertWalkedAnswers(_ document: Document, line: UInt = #line) {
        let found = document.nodes(flagged: LOOM_NODE_HOLDS_TOOLTIP)
        for index in document.nodes.indices {
            XCTAssertEqual(found.contains(Int32(index)), walked(document, from: Int32(index), [.tooltip]), "\(index)", line: line)
        }
    }

    func testTooltipAnswersMatchAWalk() throws {
        let document = try LoomCompiler.compile(Self.handled)
        assertWalkedAnswers(document)
        var edited = document
        for index in edited.nodes.indices { edited.nodes[index].props.removeAll { [.onAppear, .tooltip].contains($0.key) } }
        XCTAssertTrue(edited.nodes(flagged: LOOM_NODE_HOLDS_TOOLTIP).isEmpty)
        assertWalkedAnswers(edited)
        assertWalkedAnswers(document)
        assertWalkedAnswers(try Document(data: edited.encoded()))
    }

    func testSecureBindingsAreRecomputedAfterEdits() {
        var doc = Document(state: [StateSlot(name: "x", initial: .null)], nodes: [Node(kind: .textField, props: [Prop(.binding, .binding(0)), Prop(.secure, .expr(0))])])
        XCTAssertEqual(doc.secretSlots, [0])
        doc.nodes[0].props[1].value = .constant(false)
        XCTAssertTrue(doc.secretSlots.isEmpty)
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

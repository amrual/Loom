import LoomCompiler
import LoomGeometry
import XCTest
@testable import LoomCore

final class NodeTraitsTests: XCTestCase {
    private func features(_ e: Element) -> NodeTraits {
        let style = e.style
        var found: NodeTraits = []
        if !style.transition.isEmpty { found.insert(.transition) }
        if !style.matchedGeometry.isEmpty { found.insert(.matchedGeometry) }
        if !style.tooltip.isEmpty { found.insert(.tooltip) }
        if style.hoverColor != nil || !style.cursor.isEmpty || style.onTextAction != nil || style.selectable || style.hasMarkup || e.kind == .stepSlider { found.insert(.pointer) }
        if e.kind == .conditional { found.insert(.conditional) }
        if e.kind != .text, !style.contentTransition.isEmpty { found.insert(.containerTransitionInDocument) }
        if !e.selectorKeys.isEmpty { found.insert(.selector) }
        return found
    }

    @discardableResult
    private func assertTraitsCoverTree(_ root: Element, _ message: String = "", line: UInt = #line) -> NodeTraits {
        var found = features(root)
        for child in root.children { found.formUnion(assertTraitsCoverTree(child, message, line: line)) }
        XCTAssertTrue(root.traits.isSuperset(of: found), "\(root.kind) has \(found.rawValue), its traits are \(root.traits.rawValue) \(message)", line: line)
        return found
    }

    private func open(_ row: String, state: String = "", items: Int = 24, prelude: String = "") throws -> (runtime: LoomRuntime, list: Element) {
        let source = """
        \(prelude)
        state items = []
        \(state)
        ScrollView { List { for it in items key it.id { \(row) } } }
        """
        let values = (0..<items).map { Value.record(["id": .int($0), "title": .string("t\($0)"), "odd": .bool($0 % 2 == 1)]) }
        let runtime = LoomRuntime(document: try LoomCompiler.compile(source), initialState: ["items": .list(values)], trust: .app)
        return (runtime, try XCTUnwrap(runtime.lazyForEaches.first))
    }

    func testEveryModifierReachesTheViewsAroundItAndNoOthers() throws {
        let cases: [(String, NodeTraits)] = [
            (#"Text("a").transition("fade")"#, .transition), (#"Rect().matchedGeometry("m")"#, .matchedGeometry),
            (#"Rect().tooltip("t")"#, .tooltip), (##"Rect().hoverColor("#ffffff")"##, .pointer), (#"Rect().cursor("pointingHand")"#, .pointer),
            (#"Text("**a**").markdown()"#, .pointer), (#"Text("a").selectable()"#, .pointer), (#"Text("a").onTextAction { }"#, .pointer),
            ("if on { Rect() }", .conditional), (#"for n in ["a"] key n { Text(n).selectable(pick == n) }"#, .selector),
        ]
        for (view, trait) in cases {
            let runtime = LoomRuntime(document: try LoomCompiler.compile("""
            state on = true
            state pick = "a"
            HStack { VStack { ZStack { \(view) } } Rect().frame(width: 4, height: 4) }
            """), trust: .app)
            assertTraitsCoverTree(runtime.root, view)
            var row: Element? = runtime.root
            while let e = row, e.kind != .hstack { row = e.children.first }
            let parts = try XCTUnwrap(row).children
            XCTAssertTrue(try XCTUnwrap(row).traits.contains(trait), view)
            XCTAssertTrue(parts[0].traits.contains(trait), view)
            XCTAssertEqual(parts[1].traits, [], view)
        }
    }

    func testAContainerTransitionIsKnownToEveryViewOfItsDocument() throws {
        let with = LoomRuntime(document: try LoomCompiler.compile(#"VStack { VStack { Text("a") }.contentTransition("fade") Rect() }"#), trust: .app)
        with.root.forEachDescendant { XCTAssertTrue($0.traits.contains(.containerTransitionInDocument)) }
        let textOnly = LoomRuntime(document: try LoomCompiler.compile(#"VStack { Text("a").contentTransition("numeric") Rect() }"#), trust: .app)
        textOnly.root.forEachDescendant { XCTAssertFalse($0.traits.contains(.containerTransitionInDocument)) }
    }

    func testSharedCyclicAndMissingChildrenAreAnsweredSafely() {
        let fade = Prop(.transition, .constant(.string("fade")))
        let nodes = [
            Node(kind: .vstack, children: [1, 2]), Node(kind: .hstack, children: [3]), Node(kind: .hstack, children: [3, 99]),
            Node(kind: .rect, props: [fade]), Node(kind: .vstack, children: [5]), Node(kind: .vstack, children: [4]), Node(kind: .rect),
        ]
        let table = NodeTraits.table(nodes, [])
        XCTAssertEqual(table[0...3].map(\.rawValue), Array(repeating: NodeTraits.transition.rawValue, count: 4))
        XCTAssertEqual(table[4], .all)
        XCTAssertEqual(table[5], .all)
        XCTAssertEqual(table[6], [])
    }

    func testAVeryDeepDocumentNeedsNoStack() {
        let depth = 200_000
        var nodes = (0..<depth).map { Node(kind: .vstack, children: [Int32($0 + 1)]) }
        nodes.append(Node(kind: .rect, props: [Prop(.tooltip, .constant(.string("t")))]))
        XCTAssertTrue(NodeTraits.table(nodes, []).allSatisfy { $0 == .tooltip })
    }

    func testAComponentInTheRowBringsItsFeatures() throws {
        let (runtime, list) = try open("VStack { Badge(name: it.title) }", prelude: """
        component Badge(name) { HStack { Text(name).selectable().transition("fade") Rect().matchedGeometry("m\\(name)").tooltip(name) } }
        """)
        XCTAssertTrue(list.traits.isSuperset(of: [.transition, .matchedGeometry, .tooltip, .pointer]))
        for i in 0..<4 { _ = runtime.realize(list, row: i) }
        assertTraitsCoverTree(runtime.root)
        XCTAssertEqual(runtime.pointerCensus, [.selectableText])
    }

    func testAFeatureInABranchThatOpensLaterIsKnownBeforeAndCountedAfter() throws {
        let (runtime, list) = try open(#"VStack { Text(it.title); if editing { Text("e").selectable().transition("fade").tooltip("t") } }"#, state: "state editing = false")
        for i in 0..<3 { _ = runtime.realize(list, row: i) }
        _ = runtime.flush()
        XCTAssertEqual(runtime.pointerCensus, [])
        XCTAssertTrue(try XCTUnwrap(list.lazyRows?[0]).traits.isSuperset(of: [.pointer, .transition, .tooltip]))
        let parked = try XCTUnwrap(list.lazyRows?[0])
        runtime.unrealize(list, row: 0)
        _ = runtime.realize(list, row: 5)
        XCTAssertTrue(list.lazyRows?[5] === parked)
        runtime.set("editing", .bool(true))
        _ = runtime.flush()
        XCTAssertEqual(runtime.pointerCensus, [.selectableText])
        assertTraitsCoverTree(runtime.root)
        for i in [1, 2, 5] { runtime.unrealize(list, row: i) }
        _ = runtime.flush()
        XCTAssertEqual(runtime.pointerCensus, [])
    }

    func testAReusedRowFollowsItsSelectorAndKeepsItsPaintFlag() throws {
        let (runtime, list) = try open("HStack { Rect().hidden(pick == it.id).opacity(it.odd ? 1 : 0.5) Rect() }", state: "state pick = 5")
        _ = runtime.realize(list, row: 0)
        _ = runtime.flush()
        let row = try XCTUnwrap(list.lazyRows?[0])
        let fresh = try XCTUnwrap(row.children.first).children.map(\.mayPaint)
        XCTAssertEqual(fresh, [true, false])
        runtime.unrealize(list, row: 0)
        XCTAssertTrue(runtime.realize(list, row: 5) === row)
        _ = runtime.flush()
        let parts = try XCTUnwrap(row.children.first).children
        XCTAssertEqual(parts.map(\.mayPaint), fresh)
        XCTAssertEqual(parts[0].style.opacity, 1)
        XCTAssertEqual(parts[0].selectorKeys.count, 1)
        XCTAssertTrue(parts[0].style.hidden)
        runtime.set("pick", .int(2))
        _ = runtime.flush()
        XCTAssertFalse(parts[0].style.hidden)
        runtime.set("pick", .int(5))
        _ = runtime.flush()
        XCTAssertTrue(parts[0].style.hidden)
    }

    func testRandomRowsMatchFreshOnesWhileTheyAreReused() throws {
        for seed: UInt64 in [11524429028312576047, 15786377105294016935, 5806388930803833995, 1, 2, 3, 4, 5] { try compareReusedRows(seed: seed, rounds: 25) }
    }

    private func compareReusedRows(seed: UInt64, rounds: Int) throws {
        var state = seed
        func next(_ bound: Int) -> Int {
            state ^= state << 13
            state ^= state >> 7
            state ^= state << 17
            return Int(state % UInt64(bound))
        }
        let modifiers = [#".transition("fade")"#, #".matchedGeometry("m\(it.id)")"#, #".tooltip(it.odd ? it.title : "")"#, #".cursor(on ? "pointingHand" : "")"#,
                         ##".hoverColor(it.odd ? "#ffffff" : "none")"##, ".opacity(pick == it.id ? 1 : 0.5)", ".hidden(pick == it.id)", ".zIndex(1)"]
        func view(_ depth: Int) -> String {
            let modifier = next(3) == 0 ? modifiers[next(modifiers.count)] : ""
            switch depth == 0 ? next(2) : next(6) {
            case 0: return "Text(it.title)" + (next(4) == 0 ? ".selectable(it.odd)" : "") + modifier
            case 1: return "Rect()" + modifier
            case 2: return "if on { \(view(depth - 1)) } else { \(view(depth - 1)) }"
            case 3: return "if it.odd { \(view(depth - 1)) }"
            case 4: return "for n in [1, 2] key n { \(view(depth - 1)) }"
            default: return "VStack { \(view(depth - 1)) \(view(depth - 1)) }" + modifier
            }
        }
        func shape(_ e: Element) -> String {
            let style = e.style
            return "\(e.kind)/\(e.mayPaint)/\(style.text)/\(style.tooltip)/\(style.cursor)/\(style.opacity)/\(style.selectable)/\(style.hidden)/\(style.hoverColor != nil)/\(e.selectorKeys.count)(" + e.children.map(shape).joined(separator: ",") + ")"
        }
        for round in 0..<rounds {
            let source = "VStack { \(view(3)) \(view(2)) }"
            let (runtime, list) = try open(source, state: "state on = false\nstate pick = 3")
            for _ in 0..<40 {
                let i = next(24)
                switch next(8) {
                case 0:
                    runtime.set("on", .bool(next(2) == 0))
                    _ = runtime.flush()
                case 1:
                    runtime.set("pick", .int(next(24)))
                    _ = runtime.flush()
                case 2, 3, 4: if list.lazyRows?[i] != nil { runtime.unrealize(list, row: i) }
                default: _ = runtime.realize(list, row: i)
                }
                if next(2) == 0 { _ = runtime.flush() }
            }
            _ = runtime.flush()
            let message = "seed \(seed), round \(round): \(source)"
            assertTraitsCoverTree(runtime.root, message)
            let (fresh, freshList) = try open(source, state: "state on = \(runtime.value(of: "on")?.isTruthy == true)\nstate pick = \(runtime.value(of: "pick")?.asInt ?? 0)")
            for i in 0..<24 {
                guard let row = list.lazyRows?[i] else { continue }
                XCTAssertEqual(shape(row), shape(try XCTUnwrap(fresh.realize(freshList, row: i))), message)
            }
            _ = fresh.flush()
            XCTAssertEqual(runtime.pointerCensus, fresh.pointerCensus, message)
            XCTAssertEqual(runtime.realizedTooltipCount, fresh.realizedTooltipCount, message)
        }
    }
}

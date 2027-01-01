import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class DecodeOptimizationTests: XCTestCase {
    func testEveryInstructionAndActionSurvivesARead() throws {
        let code: [Instr] = [
            .frame(3), .push(.double(-2.5)), .store(2), .slot(0), .local(2), .field("key"), .index,
            .unary(.neg), .binary(.add), .jumpIfFalse(12), .shortCircuit(.coalesce, 12), .jump(12),
            .call(.upper, 1), .concat(2), .makeList(3), .makeRecord(["x", "y", "x"]),
            .host(0, 3), .apply(1, 2), .each(.map, 1, 4)
        ]
        let leaf: [ActionOp] = [.toggle(slot: 0)]
        let branches = [LoomAwaitBranch(function: 0, args: [0, 1]), LoomAwaitBranch(function: 1, args: [1])]
        let ops: [ActionOp] = [
            .set(slot: 0, expr: 1), .append(slot: 0, expr: 1), .remove(slot: 0, index: 1),
            .emit(name: "event", args: [1, 0]), .setField(slot: 0, index: 1, field: "key", expr: 0),
            .animate(duration: 420, ops: leaf), .ifElse(cond: 0, then: [], otherwise: leaf),
            .host(function: 1, args: [0]), .bind(expr: 1), .setLocal(index: 255, expr: 0),
            .setIndex(slot: 0, index: 1, expr: 0),
            .timer(kind: .after, key: nil, delay: 0, target: .discard, ops: leaf),
            .timer(kind: .every, key: nil, delay: 1, target: .bind, ops: []),
            .timer(kind: .debounce, key: 0, delay: 1, target: .local(5), ops: []),
            .timer(kind: .throttle, key: 1, delay: 0, target: .state(0), ops: leaf),
            .cancelTimer(expr: 1),
            .awaitHost(function: 0, args: [1], timeout: -1, resultLocal: 3, resume: 1, catchLocal: -1, onError: -1),
            .jump(action: 1),
            .awaitGroup(race: true, branches: branches, timeout: 1, resultLocal: 0, resume: 1, catchLocal: 4, onError: 0)
        ]
        let document = Document(
            state: [StateSlot(name: "rows", initial: .list([.record(["key": .int(1)])]))],
            exprs: [Expr(code: code), Expr(code: [.local(1)])],
            actions: [Action(ops: ops, exclusive: true), Action(ops: leaf)],
            nodes: [Node(kind: .spacer)], functions: ["host.first", "host.second"]
        )
        let data = document.encoded()
        XCTAssertEqual(try Document(data: data), document)
        XCTAssertEqual(try Document(data: data).encoded(), data)
    }

    func testSummaryStopsAtTheHeader() throws {
        let header = Data([76, 79, 79, 77, 2, 0, 2, 1, 97, 3, 97, 46, 98, 0, 1, 0, 2, 1, 1])
        assertFailure(header, "unexpected end", at: header.count)
        assertFailure(header.prefix(12), "string past end", at: 10)
    }

    func testDecodedTablesPreserveOrderAndRepeatedRecordKeys() throws {
        for count in [0, 1, 17, 64] {
            let functions = (0..<count).map { "host.call\($0)" }
            let handlers = (0..<count).map { Handler(name: "handle\($0)", parameters: $0 % 4, action: 0) }
            let slots = (0..<count).map { StateSlot(name: "s\($0)", initial: .null) }
            let sources = (0..<count).map { Source(slot: Int32($0), function: Int32(count - 1 - $0), args: [0]) }
            let keys = (0..<count).map { "field\($0 % 13)" }
            let code = (0..<count).map { Instr.push(.int($0)) } + [.makeRecord(keys)]
            let document = Document(
                state: slots, exprs: [Expr(code: code)], actions: [Action(ops: [])],
                nodes: [Node(kind: .spacer)], functions: functions, handlers: handlers, sources: sources
            )
            let data = document.encoded()
            let decoded = try Document(data: data)
            XCTAssertEqual(decoded, document)
            XCTAssertEqual(decoded.encoded(), data)
            guard case let .makeRecord(record) = decoded.exprs[0].code.last else { return XCTFail() }
            XCTAssertEqual(record.keys, keys)
            XCTAssertThrowsError(try Document(data: data.dropLast()))
        }
    }

    private func document(_ lists: [[Prop]]) -> Document {
        Document(nodes: [Node(kind: .vstack, children: lists.indices.map { Int32($0 + 1) })] + lists.map { Node(kind: .rect, props: $0) }, root: 0)
    }

    private func arrays(_ document: Document) -> Int {
        var kept: [[Prop]] = []
        for node in document.nodes where !node.props.isEmpty {
            let isKept = kept.contains { known in
                let a = known[...], b = node.props[...]
                return a.span.isIdentical(to: b.span)
            }
            if !isKept { kept.append(node.props) }
        }
        return kept.count
    }

    func testEqualListsShareOneArrayAndDifferentOnesKeepTheirValues() throws {
        let shape = LoomRecord(["bold": .bool(true), "size": .int(12)])
        let values: [Value] = [.null, .bool(false), .int(7), .int(-7_000_000_000), .int(.max), .double(1.5), .string("a"), .string("b"), .list([]), .list([.int(1), .null]),
                               .list([.list([.int(2)]), .string("a")]), .record(shape), .list([.record(shape), .record(LoomRecord(["bold": .null, "size": .int(12)]))])]
        let begin = (0..<6).map { Prop(.width, .constant(.int($0))) }
        var lists: [[Prop]] = [begin, begin + begin]
        for value in values { lists += [[Prop(.height, .constant(value))], begin + [Prop(.height, .constant(value))], [Prop(.height, .constant(value)), Prop(.width, .constant(.int(3)))]] }
        lists += (0..<40).map { [Prop(.text, .constant(.string("row \($0)")))] }
        lists += (0..<40).map { [Prop(.width, .constant(.int(70 + $0))), Prop(.height, .constant(.int(3))), Prop(.cornerRadius, .constant(.int(2)))] }
        let source = document((0..<1_500).map { lists[($0 &* 31) % lists.count] } + [[]])
        let data = source.encoded(), decoded = try Document(data: data)
        XCTAssertEqual(decoded, source)
        XCTAssertEqual(decoded.encoded(), data)
        XCTAssertEqual(arrays(decoded), lists.count)
    }

    func testRecordsWithTheSameKeysShareOneLiteralAndKeepTheirSpelling() throws {
        let keys: [[String]] = [["a", "b"], ["b", "a"], ["a"], [], ["a", "a"], ["é", "b"], ["a", "b"], ["b", "a"]]
        let source = Document(exprs: keys.map { names in Expr(code: names.map { .push(.string($0)) } + [.makeRecord(names)]) }, nodes: [Node(kind: .spacer)])
        let decoded = try Document(data: source.encoded())
        XCTAssertEqual(decoded, source)
        let literals = decoded.exprs.map { expression -> LoomRecordLiteral? in
            if case let .makeRecord(literal)? = expression.code.last { return literal }
            return nil
        }
        XCTAssertEqual(literals.map { $0?.keys }, keys)
        XCTAssertTrue(literals[0] === literals[6])
        XCTAssertTrue(literals[1] === literals[7])
        XCTAssertFalse(literals[0] === literals[1])
    }

    func testDocumentsWhoseCallersMatchButCalleesDifferStayDifferent() throws {
        func page(_ slot: Int32) -> Document {
            Document(state: [StateSlot(name: "a", initial: 1), StateSlot(name: "b", initial: 2)],
                     exprs: [Expr(code: [.apply(1, 0)]), Expr(code: [.slot(slot)])],
                     nodes: [Node(kind: .text, props: [Prop(.text, .expr(0))])])
        }
        let first = try Document(data: page(0).encoded())
        let again = try Document(data: page(0).encoded())
        let other = try Document(data: page(1).encoded())
        XCTAssertEqual(first, again)
        XCTAssertEqual(first, page(0))
        XCTAssertEqual(first.hashValue, again.hashValue)
        XCTAssertEqual(first.exprs[0].code, other.exprs[0].code)
        XCTAssertNotEqual(first, other)
        XCTAssertNotEqual(page(0), page(1))
        func nested(_ tail: String) throws -> Document {
            try Document(data: LoomCompiler.compile("""
            state a = "x"
            func inner() -> string { a + "\(tail)" }
            func outer() -> string { inner() }
            VStack { HStack { Text(outer()) } }
            """, trust: .app).encoded())
        }
        XCTAssertEqual(try nested("1"), try nested("1"))
        XCTAssertNotEqual(try nested("1"), try nested("2"))
    }

    func testTheDeepestValuesAreReadOnAThreadWithASmallStack() {
        let finished = expectation(description: "finished")
        let thread = Thread {
            for (name, level) in [("list", [6, 1]), ("record", [7, 1, 0]), ("shaped record", [8, 0])] as [(String, [UInt8])] {
                func read(_ levels: Int) -> String {
                    let nested = [UInt8](repeatElement(level, count: levels - 1).joined()) + [1]
                    let prefix: [UInt8] = [76, 79, 79, 77, 6, 0, 1, 1, 97, 1, 1, 0, 0, 1, 0]
                    let body: [UInt8] = [0, 0, 0, 1, 5, 0, 0, 0, 0, 0, 0, 7, 0, 0]
                    do {
                        _ = try Document(data: Data(prefix + nested + body), limits: .bundled)
                        return "read"
                    } catch { return (error as? DecodeError)?.message ?? "\(error)" }
                }
                XCTAssertEqual(read(128), "read", name)
                XCTAssertEqual(read(129), "value too deep", name)
            }
            finished.fulfill()
        }
        thread.stackSize = 512 << 10
        thread.start()
        wait(for: [finished], timeout: 60)
    }

    func testNodeChildrenKeepElementsAcrossRunAndListForms() throws {
        var run = NodeChildren([4, 5, 6])
        let list = NodeChildren([4, 9, 6])
        XCTAssertEqual(Array(run), [4, 5, 6])
        XCTAssertEqual(Array(list), [4, 9, 6])
        XCTAssertEqual(run.count, 3)
        XCTAssertEqual(run[2], 6)
        XCTAssertEqual(run.description, "[4, 5, 6]")
        XCTAssertNotEqual(run, list)
        run.append(7)
        XCTAssertEqual(run, [4, 5, 6, 7])
        run[1] = 9
        XCTAssertEqual(run, [4, 9, 6, 7])
        run.removeLast()
        XCTAssertEqual(run, list)
        XCTAssertEqual(run.hashValue, list.hashValue)
        run.insert(1, at: 0)
        XCTAssertEqual(run.array, [1, 4, 9, 6])
        run.removeAll()
        XCTAssertTrue(run.isEmpty)
        XCTAssertEqual(run, NodeChildren())
        var empty = NodeChildren()
        empty.append(3)
        empty.append(5)
        XCTAssertEqual(empty, [3, 5])
        XCTAssertEqual(Node(kind: .vstack, children: [2, 3]), Node(kind: .vstack, children: NodeChildren([2, 3])))

        var nodes = (0..<5).map { _ in Node(kind: .spacer) }
        nodes.append(Node(kind: .hstack, children: [0, 1]))
        nodes.append(Node(kind: .hstack, children: [4, 2]))
        nodes.append(Node(kind: .zstack, children: [3]))
        nodes.append(Node(kind: .vstack, children: [5, 6, 7]))
        let document = Document(nodes: nodes, root: 8)
        let decoded = try Document(data: document.encoded())
        XCTAssertEqual(decoded, document)
        XCTAssertEqual(decoded.nodes.map { Array($0.children) }, nodes.map { Array($0.children) })
        XCTAssertEqual(decoded.encoded(), document.encoded())
    }

    private func assertFailure(_ data: Data, _ message: String, at offset: Int, limits: DecodeLimits = DecodeLimits(), context: String = "", file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertThrowsError(try Document(data: data, limits: limits), context, file: file, line: line) { error in
            XCTAssertEqual((error as? DecodeError)?.message, message, context, file: file, line: line)
            XCTAssertEqual((error as? DecodeError)?.offset, offset, context, file: file, line: line)
        }
    }

    func testIntegerExtremesAndDoubleBits() throws {
        let ints = [Int.min, -65, -64, -1, 0, 63, 64, Int.max]
        let patterns: [UInt64] = [0, 0x8000_0000_0000_0000, 0x7FF8_0000_0000_0017, 0xFFF0_0000_0000_0000]
        let document = Document(
            state: [
                StateSlot(name: "integers", initial: .list(ints.map(Value.int))),
                StateSlot(name: "doubles", initial: .list(patterns.map { .double(Double(bitPattern: $0)) })),
            ],
            nodes: [Node(kind: .spacer)]
        )
        let decoded = try Document(data: document.encoded())
        XCTAssertEqual(decoded.state.first?.initial, .list(ints.map(Value.int)))
        let doubles = try XCTUnwrap(decoded.state.dropFirst().first?.initial.asList)
        XCTAssertEqual(doubles.count, patterns.count)
        for (value, bits) in zip(doubles, patterns) {
            guard case let .double(double) = value else { return XCTFail("expected double") }
            XCTAssertEqual(double.bitPattern, bits)
        }
    }

    func testNegativeVectorBudgetsFailAfterTheFirstVector() throws {
        let empty = Document(nodes: [Node(kind: .spacer)])
        let image = try LoomSVG.compile("<svg width='1' height='1' viewBox='0 0 1 1'/>").vector
        let single = Document(nodes: empty.nodes, vectors: [image]).encoded()
        let two = Document(nodes: empty.nodes, vectors: [image, image]).encoded()
        for key: WritableKeyPath<VectorLimits, Int> in [\.maxNodes, \.maxPoints] {
            var limits = DecodeLimits()
            limits.vectors[keyPath: key] = -1
            let noVectors = empty.encoded()
            XCTAssertEqual(try Document(data: noVectors, limits: limits), empty)
            for data in [single, two] { assertFailure(data, "vectors over limit", at: single.count, limits: limits) }
        }
    }
}

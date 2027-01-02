import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class DecodeOptimizationTests: XCTestCase {
    func testSummaryStopsAtTheHeader() throws {
        let header = Data([76, 79, 79, 77, 2, 0, 2, 1, 97, 3, 97, 46, 98, 0, 1, 0, 2, 1, 1])
        assertFailure(header, "unexpected end", at: header.count)
        assertFailure(header.prefix(12), "string past end", at: 10)
    }

    func testDecodedTablesPreserveTheirOrder() throws {
        for count in [0, 1, 17, 64] {
            let functions = (0..<count).map { LoomFunction("call\($0)", ["of"], kind: .source, summary: "") }
            let libraries = LoomLibraries([LoomLibrary(name: "api", summary: "", functions: functions)])
            let lines = (0..<count).map { "state s\($0) = \($0) from api.call\(count - 1 - $0)(\($0))\non handle\($0)(\(["a", "b", "c"].prefix($0 % 4).joined(separator: ", "))) { s\($0) = 0 }" }
            let compiled = try LoomCompiler.compile((["import api"] + lines + ["Spacer()"]).joined(separator: "\n"), libraries: libraries), data = compiled.encoded()
            let decoded = try Document(data: data)
            XCTAssertEqual(decoded, compiled)
            XCTAssertEqual(decoded.encoded(), data)
            XCTAssertEqual(decoded.state, (0..<count).map { StateSlot(name: "s\($0)", initial: .int($0)) })
            XCTAssertEqual(decoded.handlers.map { "\($0.name) \($0.parameters)" }, (0..<count).map { "handle\($0) \($0 % 4)" })
            XCTAssertEqual(decoded.sources.map { "\($0.slot) " + decoded.functions[Int($0.function)] }, (0..<count).map { "\($0) api.call\(count - 1 - $0)" })
            XCTAssertThrowsError(try Document(data: data.dropLast()))
        }
    }

    func testDocumentsWhoseCallersMatchButCalleesDifferStayDifferent() throws {
        func nested(_ tail: String) throws -> Document {
            try Document(data: LoomCompiler.compile("""
            state a = "x"
            func inner() -> string { a + "\(tail)" }
            func outer() -> string { inner() }
            VStack { HStack { Text(outer()) } }
            """, trust: .app).encoded())
        }
        let first = try nested("1"), again = try nested("1")
        XCTAssertEqual(first, again)
        XCTAssertEqual(first.hashValue, again.hashValue)
        XCTAssertNotEqual(try nested("1"), try nested("2"))
    }

    func testTheDeepestValuesAreReadOnAThreadWithASmallStack() {
        let finished = expectation(description: "finished")
        let thread = Thread {
            for (name, level) in [("list", [6, 1]), ("record", [7, 1, 0]), ("shaped record", [8, 0])] as [(String, [UInt8])] {
                func read(_ levels: Int) -> String {
                    let nested = [UInt8](repeatElement(level, count: levels - 1).joined()) + [1]
                    do {
                        _ = try Document(data: encodedPage(nested), limits: .bundled)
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

    private func assertFailure(_ data: Data, _ message: String, at offset: Int, limits: DecodeLimits = DecodeLimits(), context: String = "", file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertThrowsError(try Document(data: data, limits: limits), context, file: file, line: line) { error in
            XCTAssertEqual((error as? DecodeError)?.message, message, context, file: file, line: line)
            XCTAssertEqual((error as? DecodeError)?.offset, offset, context, file: file, line: line)
        }
    }

    func testIntegerExtremesAndDoubleBits() throws {
        let ints = [Int.min, -65, -64, -1, 0, 63, 64, Int.max]
        let patterns: [UInt64] = [0, 0x8000_0000_0000_0000, 0x7FF8_0000_0000_0017, 0xFFF0_0000_0000_0000]
        let integers = ints.flatMap { value -> [UInt8] in
            var rest = UInt64(bitPattern: Int64((value << 1) ^ (value >> 63))), bytes: [UInt8] = [3]
            while rest >= 0x80 { (bytes, rest) = (bytes + [UInt8(rest & 0x7f) | 0x80], rest >> 7) }
            return bytes + [UInt8(rest)]
        }
        let numbers = patterns.flatMap { bits -> [UInt8] in [4] + (UInt64(0)..<8).map { UInt8(bits >> ($0 * 8) & 0xff) } }
        var state: [UInt8] = [6, 2, 6, UInt8(ints.count)]
        state += integers + [6, UInt8(patterns.count)]
        let decoded = try Document(data: encodedPage(state + numbers))
        let lists = try XCTUnwrap(decoded.state.first?.initial.asList)
        XCTAssertEqual(lists.first, .list(ints.map(Value.int)))
        let doubles = try XCTUnwrap(lists.last?.asList)
        XCTAssertEqual(doubles.count, patterns.count)
        for (value, bits) in zip(doubles, patterns) {
            guard case let .double(double) = value else { return XCTFail("expected double") }
            XCTAssertEqual(double.bitPattern, bits)
        }
    }

    func testNegativeVectorBudgetsFailAfterTheFirstVector() throws {
        let image = try LoomSVG.compile("<svg width='1' height='1' viewBox='0 0 1 1'/>").vector.encoded()
        let single = encodedPage(vectors: [image]), two = encodedPage(vectors: [image, image])
        for key: WritableKeyPath<VectorLimits, Int> in [\.maxNodes, \.maxPoints] {
            var limits = DecodeLimits()
            limits.vectors[keyPath: key] = -1
            XCTAssertNoThrow(try Document(data: encodedPage(), limits: limits))
            for data in [single, two] { assertFailure(data, "vectors over limit", at: single.count, limits: limits) }
        }
    }
}

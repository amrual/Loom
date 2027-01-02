import XCTest
@testable import LoomCore

final class PagePacketTests: XCTestCase {
    func testAPacketHoldsEveryValueByteForByte() {
        let value = Value.list([.null, .bool(false), .bool(true), .int(-2), .double(1.5), .double(-0.0), .string("é"), .list([]), .record(["b": .int(256), "a": .string("")])])
        XCTAssertEqual(LoomRustPacket(value).bytes, Array("LPI1".utf8) + [6, 9, 0, 0, 0, 0, 1, 2, 3, 254, 255, 255, 255, 255, 255, 255, 255, 4, 0, 0, 0, 0, 0, 0, 248, 63,
                                                                          4, 0, 0, 0, 0, 0, 0, 0, 128, 5, 2, 0, 0, 0, 195, 169, 6, 0, 0, 0, 0,
                                                                          7, 2, 0, 0, 0, 1, 0, 0, 0, 97, 5, 0, 0, 0, 0, 1, 0, 0, 0, 98, 3, 0, 1, 0, 0, 0, 0, 0, 0])
        XCTAssertEqual(LoomRustPacket(.double(-0.0)).bytes, Array("LPI1".utf8) + [4, 0, 0, 0, 0, 0, 0, 0, 128])
        XCTAssertEqual(LoomRustPacket(.spans(LoomParsedSpans(plain: "hi"))).bytes, LoomRustPacket(.list([.record(["text": .string("hi")])])).bytes)
        XCTAssertEqual(LoomRustPacket(value).bytes, LoomRustPacket.encodeFallback(value))
        for size in [CGSize(width: 0, height: 0), CGSize(width: -0.0, height: 123.5), CGSize(width: 412.25, height: 9999.75)] {
            XCTAssertEqual(LoomRustPacket.size(size), LoomRustPacket(.list([.double(Double(size.width)), .double(Double(size.height))])).bytes)
        }
    }

    func testFastPacketMatchesFallbackOnShapesStringsDoublesAndSpans() {
        let bridged = NSString(string: "héllo 😀 world!") as String
        let strings = (0 ... 96).map { String(repeating: "x", count: $0) } + ["", "a", "é", "😀", bridged]
        var cases: [Value] = strings.map { .string($0) }
        for count in [0, 1, 2, 7, 8, 9, 15, 16, 17, 60] {
            let doubles = (0 ..< count).map { Value.double(Double($0) * 0.125 - 1.0) }
            cases.append(.list(doubles))
            cases.append(.list(doubles + [.string("tail"), .null]))
            cases.append(.list([.int(1)] + doubles))
        }
        for keyLen in [0, 1, 3, 4, 5, 11, 12, 13, 25] {
            cases.append(.record([String(repeating: "k", count: keyLen): .null]))
        }
        let shared = LoomShape.of(["a", "b", "longKeyNameHere", "s", "w"])
        let alt = LoomShape.of(["id", "z"])
        let rows: [Value] = (0 ..< 24).map { i in
            if i % 3 == 0 {
                return .record(LoomRecord(shape: alt, values: [.int(i), .spans(LoomParsedSpans(plain: "span \(i)"))]))
            }
            return .record(LoomRecord(shape: shared, values: [
                .string(strings[i % strings.count]),
                .bool(i % 2 == 0),
                .double(Double(i)),
                .spans(LoomParsedSpans(plain: "msg \(i)")),
                .list((0 ..< (i % 18)).map { .double(Double($0)) }),
            ]))
        }
        cases.append(.list(rows))
        cases.append(.list((0 ... 255).map { .double(Double($0) / 100) }))
        cases.append(.list([.double(-0.0), .double(.nan), .double(.infinity), .double(.leastNonzeroMagnitude)]))
        cases.append(.list([.double(0.01), .double(2.55), .string("tail")]))
        let wide = LoomRecord(pairs: (0 ..< 80).map { ("field_\($0)", .int($0)) })
        cases.append(.list([.record(wide), .record(wide)]))
        for sent in cases {
            XCTAssertEqual(LoomRustPacket(sent).bytes, LoomRustPacket.encodeFallback(sent))
            XCTAssertEqual(LoomRustPacket(sent, compact: true).bytes, LoomRustPacket.encodeFallback(sent, compact: true))
        }
    }

    func testRandomValuesComeBackFromAPacket() {
        var random = SystemRandomNumberGenerator()
        func number() -> UInt64 { random.next() >> UInt64.random(in: 0 ... 63, using: &random) }
        func value(_ depth: Int) -> Value {
            switch Int.random(in: 0 ... (depth < 5 ? 7 : 4), using: &random) {
            case 0: return .null
            case 1: return .bool(Bool.random(using: &random))
            case 2: return .int(Int(truncatingIfNeeded: number()))
            case 3: return .double(Double(number()) / 3)
            case 4: return .string(String(repeating: "aé😀", count: Int(number() % 90)))
            case 5: return .list((0 ..< number() % 40).map { _ in .double(Double(number())) } + [value(depth + 1)])
            case 6: return .list((0 ..< number() % 9).map { _ in value(depth + 1) })
            default: return .record(LoomRecord(pairs: (0 ..< number() % 90).map { ("key \($0)", value(depth + 3)) }))
            }
        }
        for _ in 0 ..< 500 {
            let sent = value(0)
            let bytes = LoomRustPacket(sent).bytes
            XCTAssertEqual(bytes, LoomRustPacket.encodeFallback(sent))
            XCTAssertEqual(LoomRustPacket(sent, compact: true).bytes, LoomRustPacket.encodeFallback(sent, compact: true))
            var reader = LoomRustReader(Array(bytes.dropFirst(4)))
            XCTAssertEqual(reader.value(), sent)
            XCTAssertTrue(reader.isAtEnd)
        }
    }
}

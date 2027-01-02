import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class SVGTests: XCTestCase {
    func testCompileForwardsEachLimit() throws {
        let limits = VectorLimits(maxNodes: 12, maxPoints: 64, maxStops: 3, maxDepth: 6, maxGradients: 2,
                                  maxClips: 4, maxDash: 8, maxSourceBytes: 4096, maxUseDepth: 5)
        let square = "<rect width='1' height='1'/>"
        func page(_ body: String) -> String { "<svg viewBox='0 0 9 9'>\(body)</svg>" }
        func gradient(_ i: Int, _ count: Int) -> String {
            let stops = String(repeating: "<stop offset='0'/>", count: count)
            return "<linearGradient id='g\(i)'>\(stops)</linearGradient><rect width='1' height='1' fill='url(#g\(i))'/>"
        }
        func clips(_ count: Int) -> String {
            (0..<count).map { "<clipPath id='c\($0)'>\(square)</clipPath><rect width='1' height='1' clip-path='url(#c\($0))'/>" }.joined()
        }
        func uses(_ count: Int) -> String {
            let groups = (1..<count).map { "<g id='u\($0)'><use href='#u\($0 + 1)'/></g>" }.joined()
            return "<defs>\(groups)<rect id='u\(count)' width='1' height='1'/></defs><use href='#u1'/>"
        }
        func check(_ n: Int, _ message: String, warning: Bool = false, body: (Int) -> String) throws {
            XCTAssertEqual(try LoomSVG.compile(page(body(n)), limits: limits).warnings, [], message)
            let over = page(body(n + 1))
            if warning {
                XCTAssertEqual(try LoomSVG.compile(over, limits: limits).warnings, [message])
            } else {
                XCTAssertThrowsError(try LoomSVG.compile(over, limits: limits)) {
                    XCTAssertEqual(($0 as? SVGError)?.message, message)
                }
            }
        }
        try check(12, "more than 12 drawn elements") { String(repeating: square, count: $0) }
        try check(63, "path data has an error; drawn up to it", warning: true) { "<path d='M0 0\(String(repeating: "l1 1", count: $0))'/>" }
        try check(3, "a gradient has more than 3 stops") { gradient(0, $0) }
        try check(20, "elements nested deeper than 22") { String(repeating: "<g>", count: $0) + String(repeating: "</g>", count: $0) }
        try check(2, "more than 2 gradients") { (0..<$0).map { gradient($0, 2) }.joined() }
        try check(4, "more than 4 clip paths", body: clips)
        try check(8, "stroke-dasharray longer than 8 is cut", warning: true) {
            "<path d='M0 0H9' stroke='red' stroke-dasharray='1 2 3 4 5 6 7 8\($0 == 8 ? "" : " 9 10")'/>"
        }
        try check(4096, "document is larger than 4096 bytes") { String(repeating: " ", count: $0 - page("").utf8.count) }
        try check(5, "<use> nested deeper than 5", body: uses)
    }

    func testVectorsOfADocumentKeepTheirOwnBytes() throws {
        let pictures = try ["<rect width='9' height='9' fill='red'/>", "<circle r='3' filter='drop-shadow(1 2)'/><path d='M0 0h9' stroke='blue'/>"].map {
            try LoomSVG.compile("<svg viewBox='0 0 9 9'>\($0)</svg>").vector
        }
        let bytes = encodedPage(vectors: pictures.map { $0.encoded() })
        let read = try Document(data: bytes)
        XCTAssertEqual(read.vectors, pictures)
        XCTAssertEqual(read.encoded(), bytes)
    }

    func testAnotherSpellingOfAVectorStaysInItsDocument() throws {
        let sliceOffset = 26
        var picture = try LoomSVG.compile("<svg viewBox='0 0 9 9' preserveAspectRatio='xMidYMid slice'><rect width='9' height='9'/></svg>").vector.encoded()
        XCTAssertEqual(picture[sliceOffset], 1)
        picture[sliceOffset] = 2
        let bytes = encodedPage(vectors: [picture])
        let read = try Document(data: bytes)
        XCTAssertEqual(read.vectors.map { $0.encoded() }, [picture])
        XCTAssertEqual(read.encoded(), bytes)
    }

    func testARefusedVectorSaysWhereAndWhy() throws {
        let bytes = try LoomSVG.compile("<svg viewBox='0 0 9 9'><rect width='9' height='9'/></svg>").vector.encoded()
        func check(_ bytes: [UInt8], _ message: String, at offset: Int, limits: VectorLimits = .app) {
            XCTAssertThrowsError(try LoomVector.decode(bytes, limits: limits)) {
                XCTAssertEqual(($0 as? DecodeError)?.message, message)
                XCTAssertEqual(($0 as? DecodeError)?.offset, offset)
            }
        }
        XCTAssertNoThrow(try LoomVector.decode(bytes))
        check(bytes + [0], "trailing bytes", at: bytes.count)
        check([], "unexpected end", at: 0)
        var few = VectorLimits.app
        few.maxNodes = 0
        check(bytes, "value 1 over limit 0", at: 72, limits: few)
    }
}

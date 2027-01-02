import XCTest
import LoomGeometry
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

    func testCompileCountsItsSteps() throws {
        var steps = 7
        let svg = "<svg viewBox='0 0 100 100'><rect width='9' height='9' filter='drop-shadow(1 2)'/></svg>"
        _ = try LoomSVG.compile(svg, limits: .app, steps: &steps)
        XCTAssertEqual(steps, 48)
    }

    func testAVectorKnowsItsSizePlaceAndColor() throws {
        func vector(_ attributes: String, _ body: String) throws -> LoomVector { try LoomSVG.compile("<svg \(attributes)>\(body)</svg>").vector }
        let blue = "<rect x='10' y='20' width='4' height='4' fill='#1122cc' fill-opacity='.5'/>"
        let wide = try vector("width='24' height='36' viewBox='10 20 12 12'", blue)
        XCTAssertEqual(wide.size, CGSize(width: 24, height: 36))
        XCTAssertEqual(wide.fit, CGAffineTransform(a: 2, b: 0, c: 0, d: 2, tx: -20, ty: -34))
        XCTAssertEqual(wide.solidColor, 0x1122_ccff)
        let stretched = try vector("width='24' height='36' viewBox='10 20 12 12' preserveAspectRatio='none'", blue + "<path d='M0 0h1v1z'/>")
        XCTAssertEqual(stretched.fit, CGAffineTransform(a: 2, b: 0, c: 0, d: 3, tx: -20, ty: -60))
        XCTAssertNil(stretched.solidColor)
        XCTAssertEqual(try vector("viewBox='0 0 9 9'", "<path d='M0 0h1v1z' fill='currentColor'/>").solidColor, 0xff)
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

    func testKnownPictureDigestAndByteRangePathParity() throws {
        func fingerprint(_ bytes: [UInt8]) -> UInt64 {
            var hash: UInt64 = 0xcbf2_9ce4_8422_2325
            let end = bytes.count / 8 * 8
            for start in stride(from: 0, to: end, by: 8) {
                var word: UInt64 = 0
                for i in 0..<8 { word |= UInt64(bytes[start + i]) << (8 * i) }
                hash = (hash ^ word) &* 0x9e37_79b9_7f4a_7c15
                hash ^= hash >> 32
            }
            return bytes[end...].reduce(hash) { ($0 ^ UInt64($1)) &* 0x100_0000_01b3 }
        }
        let svg = """
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
          <defs>
            <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
              <stop offset="0%" stop-color="#ff3366"/>
              <stop offset="100%" stop-color="#2288ee" stop-opacity="0.75"/>
            </linearGradient>
            <clipPath id="c"><rect x="2" y="2" width="60" height="60" rx="8"/></clipPath>
          </defs>
          <g clip-path="url(#c)" transform="translate(1, 2) scale(0.95)">
            <path d="M8 12 L24 12 H36 V28 C40 30 44 38 36 44 S20 50 16 42 Q12 36 18 30 T14 20 A6 4 15 0 1 22 18 Z" fill="url(#g)" stroke="#112233" stroke-width="1.5" stroke-dasharray="4 2" stroke-linecap="round"/>
          </g>
        </svg>
        """
        let (compiled, warnings) = try LoomSVG.compile(svg)
        XCTAssertEqual(warnings, [])
        XCTAssertEqual(compiled.digest, 0x5edc_a7b1_9c29_f197)
        let encoded = compiled.encoded()
        XCTAssertEqual(compiled.digest, fingerprint(encoded))
        XCTAssertEqual(try LoomVector.decode(encoded), compiled)

        let pathCases = [
            "M0 0L10 20H30V40Z",
            "m1.5-2.25c1 2 3 4 5 6s2-1 4-2q-1.5.5 2 3t1-1a5 3 30 1 0 4 2z",
            "M.5.25-.5-.75L1e2-2.5e-1Z",
            "M10 10 C20 20 30 10 40 20 M0 0 h5 v-5 z",
        ]
        for pathText in pathCases {
            let plain = try LoomSVG.compile("<svg viewBox='0 0 64 64'><path d='\(pathText)'/></svg>").vector
            let entityEscaped = pathText.replacingOccurrences(of: "M", with: "&#77;").replacingOccurrences(of: "m", with: "&#109;")
            let decodedAttr = try LoomSVG.compile("<svg viewBox='0 0 64 64'><path d='\(entityEscaped)'/></svg>").vector
            XCTAssertEqual(plain.digest, decodedAttr.digest, pathText)
            XCTAssertEqual(plain, decodedAttr, pathText)
            XCTAssertEqual(plain.digest, fingerprint(plain.encoded()), pathText)
        }
    }
}

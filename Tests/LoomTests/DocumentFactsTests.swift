import XCTest
import LoomCompiler
@testable import LoomCore

final class DocumentFactsTests: XCTestCase {
    func testTheNodeCountOfADecodedDocumentComesFromTheDecoder() throws {
        let document = try LoomCompiler.compile(#"VStack { Text("a") HStack { Rect() Rect() } }"#)
        XCTAssertEqual(document.nodeCount, 5)
        let decoded = try Document(data: document.encoded())
        XCTAssertEqual(decoded.nodeCount, 5)
        XCTAssertFalse(decoded.usesModelAssets)
        XCTAssertEqual(Document().nodeCount, 1)
    }

    func testADocumentIsWrittenWithTheTitleAndTheMetadataItWasGiven() throws {
        let rows = Value.list((0..<256).map { .record(["id": .int($0)]) }), long = String(repeating: "x", count: 1 << 20)
        var document = try LoomCompiler.compile("meta title = \"Old\"\nmeta width = 320\nText(\"a\")")
        let bytes = document.encoded(), title = document.title
        document.title = title
        XCTAssertEqual(document.encoded(), bytes)
        document.title = "News"
        document.meta["rows"] = rows
        document.meta["long"] = .string(long)
        let read = try Document(data: document.encoded())
        XCTAssertEqual(read, try Document(data: read.encoded()))
        XCTAssertEqual(read.title, "News")
        XCTAssertEqual(read.meta, document.meta)
        XCTAssertEqual(read.meta["width"], .int(320))
        XCTAssertEqual(read.nodeCount, 1)
        XCTAssertEqual(try Document(data: Document(meta: ["rows": rows]).encoded()).meta["rows"], rows)
    }
}

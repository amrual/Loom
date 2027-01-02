import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LongParagraphTests: XCTestCase {
    private final class CountedText: NSString, @unchecked Sendable {
        var units: [UInt16] = []
        var reads = 0
        override var length: Int { units.count }
        override func character(at index: Int) -> unichar {
            reads += 1
            return units[index]
        }
        override func copy(with zone: NSZone? = nil) -> Any { self }
    }

    func testAViewReadsEachLetterOfALongParagraphAFewTimes() throws {
        let document = try LoomCompiler.compile("""
        state paragraph = ""
        Text(paragraph).font(size: 13).id("text")
        """, trust: .app)
        for sentence in ["The quick brown fox jumps over the lazy dog, ", "Съешь же ещё этих мягких французских булок, "] {
            let paragraph = CountedText()
            paragraph.units = Array(String(repeating: sentence, count: 100).utf16)
            let view = openPage(document: document, initialState: ["paragraph": .string(paragraph as String)], frame: CGRect(x: 0, y: 0, width: 360, height: 4000), trust: .app)
            view.updateNow()
            XCTAssertGreaterThan(try XCTUnwrap(view.element(id: "text")).frame.height, 1000)
            XCTAssertGreaterThan(paragraph.reads, paragraph.length)
            XCTAssertLessThan(paragraph.reads, 40 * paragraph.length)
        }
    }
}

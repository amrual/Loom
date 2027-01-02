import LoomCore
import XCTest
@testable import LoomCompiler

final class CompletionCacheTests: XCTestCase {
    func testAnEditorIsKeptUntilItsWordsChange() {
        var data = LoomCompletionData()
        _ = LoomCompletion.complete("VSt", cursor: 3, data: data)
        weak var first = data.editor.object
        _ = LoomCompletion.complete("Text(\"b\")\nVSta", cursor: 14, data: data)
        XCTAssertTrue(first != nil && first === data.editor.object)
        data.images = ["page"]
        XCTAssertNil(first)
        XCTAssertNil(data.editor.object)
    }
}

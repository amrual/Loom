import XCTest
import LoomCore
@testable import LoomCompiler

final class CompilerDocAndSyntaxTests: XCTestCase {
    func testAQuestionReadsEachPageOfTheHostOnce() throws {
        let previous = LoomHostProfile.current
        defer { LoomHostProfile.current = previous }
        var reads = 0
        var page = "## Sample\nZzfixture zzfixture\nZZFIXTURE"
        LoomHostProfile.current = LoomHostProfile(name: "Sample", prelude: { nil }, docs: [
            "example": {
                reads += 1
                return page
            }
        ], libraries: { LoomLibraries.standard })
        XCTAssertNotNil(LoomDocs.lookup("grep ZZfixture zzmissing zzfixture"))
        XCTAssertEqual(reads, 1)
        page = "## Sample\nzzfixture zzmissing"
        XCTAssertTrue(try XCTUnwrap(LoomDocs.lookup("grep zzfixture zzmissing")).contains("example › Sample:"))
        XCTAssertEqual(reads, 2)
        XCTAssertTrue(LoomDocs.noMatches("zzabsent").hasSuffix(", example."))
        XCTAssertEqual(reads, 2)
        XCTAssertTrue(LoomDocs.noMatches("zzabsent zzfixture").contains("\n- zzfixture: 1 lines;"))
        XCTAssertEqual(reads, 3)
        XCTAssertEqual(LoomDocs.text("example"), page)
        XCTAssertEqual(reads, 4)
    }
}

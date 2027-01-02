#if canImport(AppKit)
#if DEBUG
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomTools
import XCTest

final class LoomMockupsCompileTests: XCTestCase {
    private func folder(_ entries: [String: String]) throws -> LoomMockupFolder {
        let directory = try temporaryFolder()
        for (name, text) in entries {
            let url = directory.appendingPathComponent("\(name).loom")
            try Data(text.utf8).write(to: url)
        }
        return LoomMockupFolder(directory: directory)
    }

    func testCompileBuildsAValidMockupThroughTheRustCompiler() throws {
        let folder = try folder([
            "hello": "Text(\"Hello\").font(size: 15).color(\"#111111\")",
            "stale": "Rect().fill(\"#3390ec\").frame(width: 30, height: 30)",
        ])

        let document = try folder.compile("hello", prelude: "")
        XCTAssertGreaterThan(document.nodeCount, 0)
        XCTAssertNotNil(try folder.compile("stale", prelude: ""))
    }

    func testCompileReportsTheBrokenLineLikeTheInProcessCompiler() throws {
        let folder = try folder(["broken": "Text(\"unterminated \""])

        var seen: LoomCompilationFailure?
        do {
            _ = try folder.compile("broken", prelude: "")
            XCTFail("Expected compilation to fail.")
        } catch let failure as LoomCompilationFailure {
            seen = failure
        } catch let error as CompileError {
            seen = LoomCompilationFailure(message: error.message, line: error.line, column: error.column, file: error.file)
        }
        let failure = try XCTUnwrap(seen)
        XCTAssertLessThan(failure.line, 3, "The broken line should be reported with a small line number.")
        XCTAssertFalse(failure.message.isEmpty)
    }

    func testUnknownMockupStillReportsTheFolderError() {
        let folder = try? folder(["ok": "Text(\"Ok\")"])
        XCTAssertThrowsError(try folder?.compile("missing", prelude: "")) { error in
            XCTAssertTrue("\(error)".contains("No mockup named missing"))
        }
    }
}
#endif
#endif
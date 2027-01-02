import Foundation
import LoomCore
@testable import LoomUI
import XCTest

final class OverrideCatalogPortableTests: XCTestCase {
    func testScreenIDRules() {
        XCTAssertTrue(LoomScreenID.isValid("news.home"))
        XCTAssertFalse(LoomScreenID.isValid("../news"))
        XCTAssertFalse(LoomScreenID.isValid("components"))
        XCTAssertEqual(["news.default.loom", "news.default.loom.sig", "news.loom"].map(LoomOverrideWatcher.isTemplate), [true, true, false])
    }

    private func write(_ sources: [String: String]) throws -> [String: URL] {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return try Dictionary(uniqueKeysWithValues: sources.map { id, text in
            let url = folder.appendingPathComponent(id + ".loom")
            try Data(text.utf8).write(to: url)
            return (id, url)
        })
    }

    func testOnlyUnreadSourcesAreReadAgain() throws {
        let files = try write(["news": "import \"./row.loom\"\r\nmeta sensitive = false", "vault": "import \"./safe.loom\"\nmeta sensitive = true", "late": "import \"./row.loom\"\nmeta sensitive = true", "row": "", "safe": ""])
        var reads: [String] = []
        var refused: Set<String> = ["late"]
        let catalog = LoomSourceCatalog()
        catalog.update(screens: files.filter { !["row", "safe"].contains($0.key) }) { url, _ in
            let id = url.deletingPathExtension().lastPathComponent
            reads.append(id)
            if refused.contains(id) { throw LoomOverrideError("not yet") }
        }
        XCTAssertNil(catalog.lockReason(of: "row"))
        XCTAssertNotNil(catalog.lockReason(of: "safe"))
        reads = []
        XCTAssertNil(catalog.lockReason(of: "row"))
        XCTAssertNotNil(catalog.lockReason(of: "safe"))
        XCTAssertEqual(catalog.importers(of: "row"), ["news"])
        XCTAssertEqual(reads, ["late", "late", "late"])
        refused = []
        XCTAssertNotNil(catalog.lockReason(of: "row"))
        XCTAssertEqual(catalog.importers(of: "row"), ["late", "news"])
        reads = []
        XCTAssertNotNil(catalog.lockReason(of: "row"))
        XCTAssertEqual(reads, [])
    }

    private func answersAboutRow(in screens: [String: URL], whileReadingAgain change: @escaping (LoomSourceCatalog) throws -> Void) -> [String?] {
        var reads = 0
        let catalog = LoomSourceCatalog()
        catalog.update(screens: screens) { url, _ in
            if url.lastPathComponent == "late.loom", reads < 2 { throw LoomOverrideError("not yet") }
            guard url.lastPathComponent == "news.loom" else { return }
            reads += 1
            if reads == 2 { try change(catalog) }
        }
        return [catalog.lockReason(of: "row"), catalog.lockReason(of: "row")]
    }

    func testAScreenThatCannotBeReadTwiceIsAskedAgain() throws {
        let screens = try write(["news": "import \"./row.loom\"\nmeta sensitive = true", "row": ""]).filter { $0.key != "row" }
        let answers = answersAboutRow(in: screens) { _ in throw LoomOverrideError("not now") }
        XCTAssertNil(answers[0])
        XCTAssertNotNil(answers[1])
    }

    func testAnswersFromBeforeAnUpdateAreNotKept() throws {
        let screens = try write(["news": "import \"./row.loom\"", "row": ""]).filter { $0.key != "row" }
        let next = try write(["news": "import \"./row.loom\"\nmeta sensitive = true", "row": ""]).filter { $0.key != "row" }
        let answers = answersAboutRow(in: screens) { catalog in
            catalog.update(screens: next)
            XCTAssertEqual(catalog.importers(of: "row"), ["news"])
        }
        XCTAssertNil(answers[0])
        XCTAssertNotNil(answers[1])
    }

    func testImportsFromBeforeAnUpdateAreNotKept() throws {
        let screens = try write(["news": "import \"./row.loom\"", "row": ""]).filter { $0.key == "news" }
        let next = try write(["news": "import \"./safe.loom\"", "row": "", "safe": ""]).filter { $0.key == "news" }
        let catalog = LoomSourceCatalog()
        catalog.update(screens: screens) { _, _ in catalog.update(screens: next) }
        XCTAssertEqual(catalog.importers(of: "row"), ["news"])
        XCTAssertEqual(catalog.importers(of: "row"), [])
        XCTAssertEqual(catalog.importers(of: "safe"), ["news"])
    }

    func testASourceThatArrivesDuringTheFirstPassIsNotLost() throws {
        let screens = try write(["late": "import \"./row.loom\"\nmeta sensitive = true", "news": "import \"./row.loom\"", "row": ""]).filter { $0.key != "row" }
        let catalog = LoomSourceCatalog()
        var isMissing = true
        catalog.update(screens: screens) { url, _ in
            guard isMissing else { return }
            if url.lastPathComponent == "late.loom" { throw LoomOverrideError("not yet") }
            isMissing = false
            XCTAssertEqual(catalog.importers(of: "row"), ["late", "news"])
        }
        XCTAssertNil(catalog.lockReason(of: "row"))
        XCTAssertEqual(catalog.importers(of: "row"), ["late", "news"])
        XCTAssertNotNil(catalog.lockReason(of: "row"))
    }

    func testAnswersFromBeforeASourceArrivedAreNotKept() throws {
        let screens = try write(["news": "import \"./row.loom\"", "late": "import \"./row.loom\"\nmeta sensitive = true", "row": ""]).filter { $0.key != "row" }
        let answers = answersAboutRow(in: screens) { XCTAssertEqual($0.importers(of: "row"), ["late", "news"]) }
        XCTAssertNil(answers[0])
        XCTAssertNotNil(answers[1])
    }
}

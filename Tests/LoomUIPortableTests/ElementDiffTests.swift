import Foundation
@testable import LoomUI
import XCTest

final class ElementDiffTests: XCTestCase {
    private func row(_ id: String?, _ kind: String = "text", frame: [Double] = [0, 0, 80, 20], text: String = "Name", path: String = "0", style: [String: Any] = [:]) -> [String: Any] {
        var row: [String: Any] = ["kind": kind, "path": path, "frame": frame, "text": text, "visible": true, "style": style]
        row["id"] = id
        return row
    }

    func testReportsWhatChangedInAnElement() throws {
        let before = [row("title", style: ["foreground": "#FF0000", "opacity": 1, "widthFrom": 4])]
        let after = [row("title", frame: [5, 0, 90, 20], text: "Other", style: ["foreground": "#00FF00", "opacity": 0.5, "widthFrom": 9])]
        let change = try XCTUnwrap(LoomElementDiff.compare(before, after).first)
        XCTAssertEqual(Set(change.keys), ["element", "moved", "resized", "text", "opacity", "recolored"])
        XCTAssertEqual(change["element"] as? String, "title")
        XCTAssertEqual(change["moved"] as? [[NSNumber]], [[0, 0], [5, 0]])
        XCTAssertEqual(change["resized"] as? [[NSNumber]], [[80, 20], [90, 20]])
        XCTAssertEqual((change["text"] as? [Any])?.compactMap { $0 as? String }, ["Name", "Other"])
        XCTAssertEqual(((change["recolored"] as? [String: Any])?["foreground"] as? [Any])?.compactMap { $0 as? String }, ["#FF0000", "#00FF00"])
    }

    func testEqualRowsAndSmallChangesAreLeftOut() {
        let style: [String: Any] = ["foreground": "#101010", "background": "#FFFFFFFF"]
        let before = [row("title", style: style)]
        XCTAssertTrue(LoomElementDiff.compare(before, before).isEmpty)
        let near = [row("title", frame: [0.5, 0, 80, 20], style: ["foreground": "#121010", "background": "#FFFFFF"])]
        XCTAssertTrue(LoomElementDiff.compare(before, near, points: 0.5, color: 2).isEmpty)
        XCTAssertEqual(LoomElementDiff.compare(before, near, points: 0.4, color: 2).count, 1)
        XCTAssertEqual(LoomElementDiff.compare(before, near, points: 0.5, color: 1).count, 1)
    }

    func testAMissingTextDiffersFromAnEmptyOne() {
        var bare = row("title", text: "")
        bare["text"] = nil
        XCTAssertEqual(LoomElementDiff.compare([bare], [row("title", text: "")]).first?["text"].map { ($0 as? [Any])?.first is NSNull }, true)
    }

    func testPairsRowsWithoutAnIdByKindAndPath() {
        let before = [row(nil, path: "0"), row(nil, path: "1"), row("same"), row("same")]
        let after = [row(nil, "image", path: "0"), row(nil, path: "1"), row("same"), row("new", frame: [1, 2, 3, 4])]
        let changes = LoomElementDiff.compare(before, after)
        XCTAssertEqual(changes.filter { $0["added"] != nil }.compactMap { $0["element"] as? String }, ["image0", "new"])
        XCTAssertEqual(changes.filter { $0["removed"] != nil }.compactMap { $0["element"] as? String }, ["text0", "same[1]"])
        XCTAssertEqual(changes.count, 4)
    }

    func testTheLimitAndUnfinishedTreesAreMarked() {
        let after = (0..<5).map { row("row\($0)") }
        let changes = LoomElementDiff.compare([], after, limit: 3)
        XCTAssertEqual(changes.count, 3)
        XCTAssertEqual(changes.last?["more"] as? Bool, true)
        var cut = row("title")
        cut["more"] = true
        XCTAssertEqual(LoomElementDiff.compare([cut], [row("title")]).last?["incomplete"] as? Bool, true)
    }

    func testReadsNumbersAndColors() {
        XCTAssertEqual(LoomElementDiff.numbers([1, 2.5]), [1, 2.5])
        XCTAssertEqual(LoomElementDiff.numbers([CGFloat(4)]), [4])
        XCTAssertNil(LoomElementDiff.numbers([1, "2"] as [Any]))
        XCTAssertNil(LoomElementDiff.numbers("1"))
        XCTAssertEqual(LoomElementDiff.channels("#0A141E"), [10, 20, 30, 255])
        XCTAssertEqual(LoomElementDiff.channels("#0A141E80"), [10, 20, 30, 128])
        for value in ["0A141E", "#0A14", "#GGGGGG", 7] as [Any] { XCTAssertNil(LoomElementDiff.channels(value)) }
    }
}

import Foundation
import XCTest
@testable import LoomCore

final class JSONByteStorageTests: XCTestCase {
    func testUTF8DecodesRecordsEscapesAndNumericForms() {
        let text = "\u{feff}" + #"[{"label":"Café \ud83d\udce8\n","id":9223372036854775807,"scaled":1.50e2,"fraction":0.125,"states":[true,null,false]}]"#
        let expected: Value = .list([.record([
            "label": .string("Café 📨\n"), "id": .int(.max), "scaled": .int(150), "fraction": .double(0.125),
            "states": .list([.bool(true), .null, .bool(false)])
        ])])
        XCTAssertEqual(LoomJSON.decodeUTF8(Data(text.utf8), maxBytes: 1024, maxNodes: 32, uniqueKeys: true), expected)
    }

    func testRecordsOfManyLayoutsKeepTheirOwnKeys() {
        var rows: [String] = []
        var expected: [Value] = []
        for row in 0..<600 {
            let names = ["id", "tag", "info", "k\(row % 41)", "état", "note"]
            var fields: [String: Value] = [:]
            var text: [String] = []
            for slot in names.indices where (row * 7) >> slot & 1 == 0 {
                let name = names[(slot + row / 3) % names.count]
                let spelling = name == "info" && row % 2 == 0 ? #"\u0069nfo"# : name
                fields[name] = slot == 2 ? .record(["id": .int(row), "tag": .null]) : .int(row * 10 + slot)
                text.append(slot == 2 ? "\"\(spelling)\" : {\"id\":\(row),\"tag\":null}" : "\"\(spelling)\":\(row * 10 + slot)")
            }
            rows.append("{" + text.joined(separator: ", ") + "}")
            expected.append(.record(fields))
        }
        let json = "[" + rows.joined(separator: ",\n") + "]"
        XCTAssertEqual(LoomJSON.parse(json), .list(expected))
        XCTAssertEqual(LoomJSON.decodeUTF8(Data(json.utf8), maxBytes: 1 << 20, maxNodes: 1 << 14, uniqueKeys: true), .list(expected))
    }

    func testPartialMatchPreservesUnicodeKeySpellingAndNestedValues() throws {
        let text = #"[{"id":1,"\u00e9":0},{"id":2,"\u00e9":0},{"id":3,"e\u0301":{"n":1,"m":2},"extraTag":true}]"#
        let value = try XCTUnwrap(LoomJSON.decodeUTF8(Data(text.utf8), maxBytes: 512, maxNodes: 32, uniqueKeys: true))
        guard case let .list(rows) = value, case let .record(row)? = rows.last else { return XCTFail("Missing record") }
        let key = try XCTUnwrap(row.keys.first { $0 == "é" })
        XCTAssertEqual(Array(key.utf8), Array("e\u{301}".utf8))
        XCTAssertEqual(row[key], .record(["m": .int(2), "n": .int(1)]))
        XCTAssertEqual(row["id"], .int(3))
        XCTAssertEqual(row["extraTag"], .bool(true))
    }
}

import Foundation
import LoomCompiler
import LoomCore
@testable import LoomTools
import XCTest

final class PortableCommandLineTests: XCTestCase {
    func testProfileValidationRejectsEscapesInvalidUTF8AndDuplicateKeys() throws {
        let folder = try temporaryFolder()
        let profileFile = folder.appendingPathComponent(LoomHostProfileFile.fileName)

        for escaped in ["../outside.json", "/etc/passwd", "\\outside.json", "C:\\outside.json"] {
            let escapedJSON = escaped.replacingOccurrences(of: "\\", with: "\\\\")
            try Data("{\"name\":\"Escape\",\"libraries\":[\"\(escapedJSON)\"]}".utf8).write(to: profileFile)
            XCTAssertThrowsError(try LoomHostProfileFile.load(folder), escaped)
        }

        var invalidUTF8 = Data(#"{"name":"Shop","libraries":[]}"#.utf8)
        invalidUTF8[10] = 0xff
        try invalidUTF8.write(to: profileFile)
        XCTAssertThrowsError(try LoomHostProfileFile.load(folder))

        try Data(#"{"name":"A","name":"B","libraries":[]}"#.utf8).write(to: profileFile)
        XCTAssertThrowsError(try LoomHostProfileFile.load(folder))
    }

    func testLibraryManifestsReadLikeTheJSONDecoder() throws {
        let file = try temporaryFolder().appendingPathComponent("shop.json")
        let whole = #"{"name":"shop","summary":"S","binding":null,"extra":[1],"functions":[{"name":"shop.buy","parameters":["item","count"],"parameterDetails":[{"name":"item","type":"string","nullable":false},{"name":"count","type":"int","nullable":true}],"optional":1,"kind":"action","access":"app","summary":"Buys","permission":"shop.buy","returnType":null,"examples":["shop.buy(1)","x"],"sensitive":"money"}]}"#
        let edits: [(String, String)] = [
            ("", ""), (#""binding":null,"#, ""), (#""binding":null"#, #""binding":"Shop""#), (#""binding":null"#, #""binding":1"#),
            (#""optional":1"#, #""optional":1.0"#), (#""optional":1"#, #""optional":1.5"#), (#""optional":1"#, #""optional":true"#),
            (#""optional":1"#, #""optional":99999999999999999999"#), (#""optional":1"#, #""optional":01"#), (#""optional":1"#, #""optional":null"#),
            (#""optional":1,"#, ""), (#""nullable":true"#, #""nullable":1"#), (#""nullable":true"#, #""nullable":null"#), (#","nullable":true"#, ""),
            (#""summary":"S""#, #""summary":null"#), (#""summary":"S""#, #""summary":"\ud800""#), (#""summary":"S""#, #""summary":"😀""#),
            (#""summary":"S""#, "\"summary\":\"\u{1}\""), (#""parameters":["item","count"]"#, #""parameters":["item",2]"#),
            (#""parameters":["item","count"]"#, #""parameters":{}"#), (#""examples":["shop.buy(1)","x"]"#, #""examples":[null]"#),
            (#""examples":["shop.buy(1)","x"]"#, #""examples":[]"#), (#""functions":["#, #""functions":[null,"#), (#""functions":["#, ##""functions":[[],"##),
            (#""extra":[1]"#, #""extra":[1,]"#), (#""extra":[1]"#, #""name":"twice""#), (#""sensitive":"money""#, #""sensitive":7"#), ("}]}", "}]"),
        ]
        for (old, new) in edits {
            let text = old.isEmpty ? whole : whole.replacingOccurrences(of: old, with: new)
            XCTAssertTrue(old.isEmpty || text != whole, old)
            let data = Data(text.utf8)
            try data.write(to: file)
            let read = Result { try JSONDecoder().decode(LoomLibraryManifest.self, from: LoomToolRequest.run("library", ["path": file.path])) }
            let expected = Result {
                guard LoomJSON.decodeUTF8(data, maxBytes: 2 << 20, maxNodes: 65_536, uniqueKeys: true) != nil else { throw LoomToolError("Invalid JSON") }
                return try JSONDecoder().decode(LoomLibraryManifest.self, from: data)
            }
            switch (read, expected) {
            case let (.success(read), .success(expected)):
                let encoder = JSONEncoder()
                encoder.outputFormatting = .sortedKeys
                XCTAssertEqual(try encoder.encode(read), try encoder.encode(expected), new)
            case let (.failure(read), .failure(expected)): XCTAssertEqual("\(read)", "\(expected)", new)
            default: XCTFail("\(new): \(read) instead of \(expected)")
            }
        }
        try Data(whole.utf8).write(to: file)
        let buy = try XCTUnwrap(LoomLibraryManifest.load(file).functions.first)
        XCTAssertEqual(buy.sensitive, .money)
        XCTAssertEqual(buy.parameterTypes, ["string", "int?"])
        for sensitive in LoomSensitivity.allCases {
            try Data(whole.replacingOccurrences(of: "\"money\"", with: "\"\(sensitive)\"").utf8).write(to: file)
            XCTAssertEqual(try LoomLibraryManifest.load(file).functions.first?.sensitive, sensitive)
        }
        try Data(whole.replacingOccurrences(of: "\"money\"", with: "\"cash\"").utf8).write(to: file)
        XCTAssertThrowsError(try LoomLibraryManifest.load(file)) { XCTAssertEqual("\($0)", "invalid function sensitivity cash") }
    }
}

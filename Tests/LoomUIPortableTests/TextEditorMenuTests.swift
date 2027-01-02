import Foundation
@testable import LoomUI
import XCTest

final class TextEditorMenuTests: XCTestCase {
    func testChangingCaseKeepsTheAttributesOfEachPart() {
        let key = NSAttributedString.Key("part")
        let text = NSMutableAttributedString(string: "stra\u{df}e", attributes: [key: 1])
        text.append(NSAttributedString(string: " weg", attributes: [key: 2]))
        func parts(_ text: NSAttributedString) -> [String] {
            var parts: [String] = []
            text.enumerateAttribute(key, in: NSRange(location: 0, length: text.length), options: []) { value, range, _ in
                parts.append("\((text.string as NSString).substring(with: range))=\(value as? Int ?? 0)")
            }
            return parts
        }
        let editor = GridEditor()
        func changed(_ command: String, _ original: NSAttributedString) -> NSAttributedString {
            editor.setAttributedText(original)
            editor.select(NSRange(location: 0, length: original.length))
            XCTAssertTrue(editor.performAction(command, sender: nil))
            return editor.attributedText
        }
        XCTAssertEqual(parts(changed("uppercaseWord:", text)), ["STRASSE=1", " WEG=2"])
        XCTAssertEqual(parts(changed("capitalizeWord:", text)), ["Stra\u{df}e=1", " Weg=2"])
        XCTAssertEqual(changed("lowercaseWord:", NSAttributedString(string: "ABC")).string, "abc")
        XCTAssertEqual(changed("cut:", text).string, "")
    }
}

import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class DirectTextBatchTests: LoomUITestCase {
    private func make(_ source: String) throws -> LoomMacPageView {
        let document = try Document(data: LoomCompiler.compile(source).encoded())
        let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 260, height: 900), rendersInitially: false)
        view.text.sharedBoxes = nil
        return shown(view)
    }

    private func texts(_ view: LoomMacPageView, rows: Int, columns: Int = 3) throws -> [String: CGRect] {
        var found: [String: CGRect] = [:]
        let elements = view.elements { $0.kind == .text }
        let ids = Set((0..<rows).flatMap { row in (0..<columns).map { "text\($0)-\(row)" } })
        XCTAssertEqual(Set(elements.map(\.style.id)), ids)
        for element in elements {
            let id = element.style.id
            let box = view.text.box(element, maxWidth: element.frame.width)
            found["\(id) \(box.string) \(box.lines.count) \(box.truncated) \(box.size)"] = try XCTUnwrap(view.pageRect(id, skipHidden: false, layoutOnly: true))
        }
        return found
    }

    func testUpdatedBatchesMatchFreshViewsAcrossWidths() throws {
        for (name, count, rounds) in [("text-batch", 2, 3), ("text-batch", 14, 3), ("text-batch", 30, 3), ("text-equal-widths", 20, 2)] {
            let source = try Self.fixture(name).replacingOccurrences(of: "range(2)", with: "range(\(count))")
            let updated = try make(source)
            for round in 1...rounds {
                set(updated, "round", .int(round))
                let fresh = try make(source.replacingOccurrences(of: "state round = 0", with: "state round = \(round)"))
                XCTAssertEqual(try texts(updated, rows: count), try texts(fresh, rows: count), "\(count) rows, round \(round)")
            }
        }
    }

    func testSkippingTheNaturalWidthKeepsLineLimitsAndHardBreaks() throws {
        var theme = LoomTheme.light
        theme.nativeFonts["body"] = LoomTextMeasure.font(.int(13))
        let texts = ["Hi\nthere", "Hi\r\nthere", "a\nbb\nc", "One long first line that has to wrap\nand a second one", "Plain words that are cut after the limit of lines", "רשומה ארוכה\nשורה שנייה"]
        let fonts = [FontSpec(size: 13), FontSpec(style: "body")]
        for font in fonts {
            for text in texts {
                for limit in 0...2 {
                    for truncation in [UInt8(0), 1, 2, TextKey.clip] {
                        let key = TextKey(text: text, font: font, lineLimit: limit, align: .start, strike: false, underline: false, truncation: truncation)
                        for width in [CGFloat(40), 110, 300] {
                            let name = "\(text) \(limit) \(truncation) \(width) \(font.style ?? "")"
                            let cold = try XCTUnwrap(isolatedTextSystem(theme).layout(key, width: width, generation: nil), name)
                            for measuresNatural in [false, true] {
                                let kept = isolatedTextSystem(theme)
                                if measuresNatural { _ = kept.box(for: key) }
                                let box = try XCTUnwrap(kept.box(for: key, width: width), name)
                                assertTextGeometry(box, cold, name)
                            }
                        }
                    }
                }
            }
        }
    }

    func testAnUpdatedBatchKeepsTheEllipsisAtAHardBreak() throws {
        let source = try Self.fixture("text-hard-break")
        let view = try make(source)
        set(view, "round", .int(1))
        let fresh = try make(source.replacingOccurrences(of: "state round = 0", with: "state round = 1"))
        XCTAssertEqual(try texts(view, rows: 20, columns: 2), try texts(fresh, rows: 20, columns: 2))
        var count = 0
        for row in 0..<20 {
            for column in 0..<2 {
                let element = try XCTUnwrap(view.element(id: "text\(column)-\(row)"))
                let box = try XCTUnwrap(view.text.box(element, maxWidth: element.frame.width))
                let line = try XCTUnwrap(box.lines.last)
                count += 1
                XCTAssertTrue(box.truncated)
                let text = (box.string as String).components(separatedBy: "\n")[0] + "\u{2026}"
                let expected = LoomCoreTextBackend.Label(text, font: view.text.cachedFont(FontSpec(size: 13))).line
                XCTAssertEqual(LoomTypesetter.lineWidth(line), LoomTypesetter.lineWidth(expected), accuracy: 0.5)
            }
        }
        XCTAssertEqual(count, 40)
    }
}

import AppKit
import CoreText
import XCTest
@testable import LoomCore
@testable import LoomUI

final class LabelLayoutOptionsTests: XCTestCase {
    typealias Label = LoomCoreTextBackend.Label
    private let font = NSFont.systemFont(ofSize: 13)
    private let body = String(repeating: "Quick brown fox jumps over the lazy dog. ", count: 12)

    func testSpanKernMatchesAttributedKern() {
        var span = Label.Span("@USER", font: font, color: .black)
        span.kern = -0.24
        let label = Label(spans: [span])
        let reference = NSAttributedString(string: "@USER", attributes: [.font: font, .foregroundColor: NSColor.black, .kern: -0.24])
        XCTAssertEqual(label.bridged.attribute(.kern, at: 0, effectiveRange: nil) as? CGFloat, -0.24)
        XCTAssertEqual(CTLineGetTypographicBounds(label.line, nil, nil, nil), CTLineGetTypographicBounds(CTLineCreateWithAttributedString(reference), nil, nil, nil))
        XCTAssertLessThan(CTLineGetTypographicBounds(label.line, nil, nil, nil), CTLineGetTypographicBounds(Label("@USER", font: font).line, nil, nil, nil))
    }

    func testSpanLinkValueKeepsItsObject() {
        let target = NSObject()
        var linked = Label.Span("here", font: font)
        linked.linkValue = target
        var named = Label.Span("there", font: font)
        named.link = "https://telegram.org"
        let label = Label(spans: [Label.Span("tap ", font: font), linked, named])
        XCTAssertNil(label.bridged.attribute(.link, at: 0, effectiveRange: nil))
        XCTAssertTrue(label.bridged.attribute(.link, at: 4, effectiveRange: nil) as AnyObject === target)
        XCTAssertEqual(label.bridged.attribute(.link, at: 8, effectiveRange: nil) as? String, "https://telegram.org")
    }

    func testSpanWithoutKernHasNoKernAttribute() {
        let label = Label(spans: [Label.Span("a", font: font)])
        XCTAssertNil(label.bridged.attribute(.kern, at: 0, effectiveRange: nil))
    }

    func testParagraphTruncationReserveLeavesRoomOnLastLine() {
        let label = Label(body, font: font, color: .black)
        let plain = TextSystem.shapeAttributedParagraph(label, width: 200, lineLimit: 2)
        let reserved = TextSystem.shapeAttributedParagraph(label, width: 200, lineLimit: 2, truncationReserve: 60)
        XCTAssertTrue(plain.truncated)
        XCTAssertTrue(reserved.truncated)
        XCTAssertEqual(reserved.lines.count, 2)
        XCTAssertLessThanOrEqual(CTLineGetTypographicBounds(reserved.lines[1].line, nil, nil, nil), 140 + 1)
        XCTAssertGreaterThan(CTLineGetTypographicBounds(plain.lines[1].line, nil, nil, nil), 180)
        XCTAssertEqual(CTLineGetStringRange(reserved.lines[0].line).length, CTLineGetStringRange(plain.lines[0].line).length)
    }

    func testParagraphMatchesAttributedParagraphShape() {
        let label = Label(body, font: font, color: .black)
        let ours = TextSystem.shapeAttributedParagraph(label, width: 240, lineLimit: 3, truncationReserve: 40, topLeadingCutout: CGSize(width: 50, height: 20))
        let reference = TextSystem.shapeAttributedParagraph(label.bridged, width: 240, lineLimit: 3, truncationReserve: 40, topLeadingCutout: CGSize(width: 50, height: 20))
        XCTAssertEqual(ours.size, reference.size)
        XCTAssertEqual(ours.lines.map(\.frame), reference.lines.map(\.frame))
        XCTAssertEqual(ours.lines.map { CTLineGetStringRange($0.line).length }, reference.lines.map { CTLineGetStringRange($0.line).length })
    }

    func testParagraphTopLeadingCutoutNarrowsFirstLineOnly() {
        let label = Label(body, font: font, color: .black)
        let plain = TextSystem.shapeAttributedParagraph(label, width: 240)
        let cut = TextSystem.shapeAttributedParagraph(label, width: 240, topLeadingCutout: CGSize(width: 80, height: 20))
        XCTAssertLessThan(CTLineGetStringRange(cut.lines[0].line).length, CTLineGetStringRange(plain.lines[0].line).length)
        XCTAssertGreaterThanOrEqual(cut.lines[0].frame.minX, 80)
        XCTAssertEqual(cut.lines[cut.lines.count - 1].frame.minX, 0)
    }

    func testLabelLayoutMiddleTruncationKeepsHeadAndTail() {
        let name = "IMG_20261219_very_long_holiday_photo_name_final.jpeg"
        let layout = LoomCoreTextBackend.LabelLayout(Label(name, font: font, color: .black), lineLimit: 1, truncation: .middle, width: 120)
        XCTAssertEqual(layout.lines.count, 1)
        XCTAssertLessThanOrEqual(layout.size.width, 120)
        let glyphs = (CTLineGetGlyphRuns(layout.lines[0]) as! [CTRun]).map { CTRunGetStringRange($0) }
        XCTAssertEqual(glyphs.first?.location, 0)
        XCTAssertEqual(glyphs.last.map { $0.location + $0.length }, name.utf16.count)
        XCTAssertGreaterThan(glyphs.count, 1)
    }

    func testLabelLayoutMiddleTruncationOnSecondLine() {
        let layout = LoomCoreTextBackend.LabelLayout(Label(body, font: font, color: .black), lineLimit: 2, truncation: .middle, width: 200)
        XCTAssertEqual(layout.lines.count, 2)
        let runs = (CTLineGetGlyphRuns(layout.lines[1]) as! [CTRun]).map { CTRunGetStringRange($0) }
        XCTAssertEqual(runs.last.map { $0.location + $0.length }, body.utf16.count)
    }
}

import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TallLetterRasterTests: XCTestCase {
    private let color = CGColor(srgbRed: 0.1, green: 0.2, blue: 0.3, alpha: 1)
    private let room: CGFloat = 60

    private let tall = """
    VStack(spacing: 60, alignment: .leading) {
        Text { Span("a "); Span("gjpqÅ").font(size: 44) }.id("span")
        Text { Span("a "); Span("Ag").font(size: 44).background("#ffff00") }.id("background")
        Text { Span("a "); Span("Ag").font(size: 44).strikethrough() }.id("strike")
        Text { Span("first line of the text\\nsecond "); Span("Ag").font(size: 44) }.id("second")
        Text("Åbig jpg").font(size: 30).lineHeight(points: 14).id("height")
        Text { Span("a "); Span("gjpq").font(size: 44) }.textAlign(.center).frame(width: 300).padding(h: 8, v: 6).id("wide")
    }.padding(60)
    """

    override func setUp() {
        super.setUp()
        TextLayer.drawsIntoStores = false
    }

    override func tearDown() {
        TextLayer.drawsIntoStores = true
        super.tearDown()
    }

    private func render(_ source: String) throws -> (view: LoomMacPageView, window: NSWindow) {
        let view = try openPage(source, width: 500, height: 900, encoded: true)
        let window = RetinaTestWindow(view, style: .titled)
        view.updateNow()
        return (view, window)
    }

    private func texts(_ view: LoomMacPageView) -> [(element: Element, layer: CALayer, box: TextBox)] {
        var found: [(element: Element, layer: CALayer, box: TextBox)] = []
        view.tree.forEachDescendant { element in
            guard element.kind == .text, let layer = view.attachmentLayer(id: element.style.id) else { return }
            found.append((element, layer, view.text.box(element, maxWidth: element.frame.width)))
        }
        return found
    }

    private func canvas(_ size: CGSize, scale: CGFloat, _ draw: (CGContext) -> Void) throws -> Data {
        let width = Int((size.width + 2 * room) * scale), height = Int((size.height + 2 * room) * scale)
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB, bitmapInfo: LoomBitmap.bgra))
        context.interpolationQuality = .none
        draw(context)
        return try XCTUnwrap(context.makeImage()?.dataProvider?.data) as Data
    }

    private func whole(_ box: TextBox, size: CGSize, scale: CGFloat, inset: Insets, align: Align) throws -> Data {
        try canvas(size, scale: scale) { context in
            context.translateBy(x: 0, y: CGFloat(context.height))
            context.scaleBy(x: scale, y: -scale)
            context.translateBy(x: room, y: room)
            TextLayer.drawText(box, in: context, bounds: CGRect(origin: .zero, size: size), color: color, inset: inset, align: align, backingScale: scale)
        }
    }

    private func centred(_ image: CGImage, size: CGSize, scale: CGFloat) throws -> Data {
        try canvas(size, scale: scale) { context in
            XCTAssertEqual((context.width - image.width) % 2, 0)
            XCTAssertEqual((context.height - image.height) % 2, 0)
            context.draw(image, in: CGRect(x: (context.width - image.width) / 2, y: (context.height - image.height) / 2, width: image.width, height: image.height))
        }
    }

    func testBitmapsHoldLettersTallerThanTheirLine() throws {
        let (view, window) = try render(tall)
        defer { window.close() }
        let texts = texts(view)
        XCTAssertEqual(texts.count, 6)
        for (element, layer, box) in texts {
            let id = element.style.id
            XCTAssertGreaterThan(box.outset.height, TextLayer.outset.height, id)
            XCTAssertEqual(box.outset.width, TextLayer.outset.width, id)
            let size = CGSize(width: ceil(layer.bounds.width), height: ceil(layer.bounds.height))
            for scale in [CGFloat(1), 2] {
                let expected = try whole(box, size: size, scale: scale, inset: element.style.padding, align: element.style.textAlign)
                let drawn = try XCTUnwrap(TextRasterizer.draw(box, color: color, size: size, scale: scale, inset: element.style.padding, align: element.style.textAlign, space: LoomRasterSpace.sRGB))
                XCTAssertEqual(CGFloat(drawn.width) / scale, size.width + 2 * box.outset.width, id)
                XCTAssertEqual(CGFloat(drawn.height) / scale, size.height + 2 * box.outset.height, id)
                let raster = try XCTUnwrap(TextRasterizer.raster(box, color: color, size: size, scale: scale, inset: element.style.padding, align: element.style.textAlign, space: LoomRasterSpace.sRGB))
                XCTAssertTrue(try centred(drawn, size: size, scale: scale) == expected, "\(id) @\(scale)x drawn whole")
                XCTAssertTrue(try centred(raster, size: size, scale: scale) == expected, "\(id) @\(scale)x cropped to its ink")
            }
        }
    }

    func testOrdinaryTextKeepsTheStandardRoom() throws {
        let (view, window) = try render("""
        VStack {
            Text("Default gjpq ÅÉ").id("default")
            Text("Title").font(size: 22, weight: "bold").id("title")
            Text("Some words that wrap onto several lines in a narrow column").font(size: 13).frame(width: 120).id("wrapped")
            Text { Span("plain "); Span("bold").bold(); Span(" code").background("#ffff00") }.id("rich")
        }
        """)
        defer { window.close() }
        let texts = texts(view)
        XCTAssertEqual(texts.count, 4)
        for (_, _, box) in texts { XCTAssertEqual(box.outset, TextLayer.outset, box.string as String) }
    }

    func testLiveBackingHoldsTallLetters() throws {
        let (view, window) = try render(tall)
        defer { window.close() }
        for (element, layer, box) in texts(view) {
            let id = element.style.id
            let (frame, at) = TextLayer.liveFrame(box, bounds: layer.bounds, inset: element.style.padding, align: element.style.textAlign)
            for (line, origin) in zip(box.lines, box.origins) {
                let ink = box.inkSpan(line, at: origin)
                XCTAssertLessThanOrEqual(frame.minY, at.y + ink.top + CGFloat(TextBox.inkPad), id)
                XCTAssertGreaterThanOrEqual(frame.maxY, at.y + ink.bottom - CGFloat(TextBox.inkPad), id)
            }
        }
    }

    func testShimmerCoversTallLetters() throws {
        let (view, window) = try render(#"VStack { Text { Span("a "); Span("gjpq").font(size: 44) }.mask("shimmer").id("t") }"#)
        defer { window.close() }
        let (_, layer, box) = try XCTUnwrap(texts(view).first)
        XCTAssertGreaterThan(box.outset.height, TextLayer.outset.height)
        XCTAssertEqual(layer.mask?.frame, layer.bounds.insetBy(dx: -box.outset.width, dy: -box.outset.height))
    }

    func testAnswerThatGrowsByATallSpanMatchesFullDrawing() throws {
        let system = TextSystem(theme: .light)
        func box(_ spans: [(text: String, size: Double?)]) throws -> TextBox {
            var key = TextKey(text: "", font: FontSpec(size: 14), lineLimit: 0, align: .start, strike: false, underline: false)
            key.markdown = "rich"
            key.spans = .list(spans.map { span in
                .record(["text": .string(span.text)].merging(span.size.map { ["size": .double($0)] } ?? [:]) { $1 })
            })
            return try XCTUnwrap(system.layout(key, width: 340, generation: nil))
        }
        let words = [(text: "Some longer text with gjpqy ", size: Double?.none)]
        let body = [(text: String(repeating: words[0].text, count: 40), size: Double?.none)]
        let boxes = try [body, body + [("Ag", 60)], body + [("Ag", 60)] + words, body + words, body + words + words].map(box)
        XCTAssertGreaterThan(Set(boxes.map(\.outset.height)).count, 1)
        let streamed = StreamedText(), banded = StreamedText()
        for box in boxes {
            let size = CGSize(width: 360, height: box.size.height + 12)
            let plan = TextRasterizer.plan(box, color: color, size: size, scale: 2, inset: Insets(top: 6, leading: 10, bottom: 6, trailing: 10), align: .start, space: LoomRasterSpace.sRGB)
            let full = try XCTUnwrap(TextRasterizer.raster(plan, box: box, color: color, scale: 2))
            let kept = try XCTUnwrap(streamed.draw(box, plan))
            XCTAssertEqual(full.height, Int((size.height + 2 * box.outset.height) * 2))
            XCTAssertTrue(try centred(kept, size: size, scale: 2) == centred(full, size: size, scale: 2))
            let bands = try XCTUnwrap(banded.drawBands(box, plan))
            let joined = try XCTUnwrap(StreamedText.join(bands.map(\.image), space: LoomRasterSpace.sRGB))
            XCTAssertTrue(try centred(joined, size: size, scale: 2) == centred(full, size: size, scale: 2))
        }
    }
}

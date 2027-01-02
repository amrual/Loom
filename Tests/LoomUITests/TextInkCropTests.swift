import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TextInkCropTests: XCTestCase {
    override func setUp() {
        super.setUp()
        TextLayer.drawsIntoStores = false
    }

    override func tearDown() {
        TextLayer.drawsIntoStores = true
        super.tearDown()
    }

    private let source = """
    VStack(spacing: 6, alignment: .leading) {
        Text("Default").id("t0")
        Text("Popcorn jumpy Quiz").id("t1").font(size: 17)
        Text("Ångström Ç ẞ Ệ ỹ ǅ ff").id("t2").font(size: 13, weight: "bold")
        Text("ไทย ภาษา ญี่ปุ่น").id("t3")
        Text("हिन्दी भाषा").id("t4")
        Text("العربية لغة").id("t5").textAlign(.end).frame(width: 300)
        Text("Centered title").id("t6").textAlign(.center).frame(width: 300)
        Text("A long text that wraps onto several lines in a narrow column, with gjpqy descenders and ÁÉÍ accents").id("t7").frame(width: 180)
        Text("Truncated long text that does not fit in one line at all").id("t8").lineLimit(1).frame(width: 140)
        Text("Struck through").id("t9").strikethrough()
        Text("Underlined text gy").id("t10").underline()
        Text("Smooth menu title").id("t11").font(size: 13).smoothFonts()
        Text("Padded").id("t12").padding(h: 12, v: 6)
        Text("Tap **bold** and *italic* fj").id("t13").markdown()
        Text("   ").id("t14")
        Text("Wide").id("t15").frame(width: 360)
        Text("ÅÄÖ̈̈ x̧̨ ꙮ").id("t16").font(size: 28, weight: "light")
        Text("Italic lean ff fl").id("t17").font(size: 22).markdown().italic()
    }.padding(10)
    """

    private func render(_ image: CGImage) -> (w: Int, h: Int, px: [UInt32]) {
        let w = image.width, h = image.height
        var px = [UInt32](repeating: 0, count: w * h)
        px.withUnsafeMutableBytes { b in
            let ctx = CGContext(data: b.baseAddress, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
            ctx.setBlendMode(.copy)
            ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        }
        return (w, h, px)
    }

    func testCroppedTextKeepsEveryInkedPixel() throws {
        let view = try openPage(source, width: 420, height: 900, encoded: true)
        let window = makeWindow(view, style: [.titled])
        defer { window.close() }
        view.updateNow()
        var checked = 0, cropped = 0
        var area = (full: 0, crop: 0)
        view.tree.forEachDescendant { e in
            guard e.kind == .text else { return }
            let box = view.text.box(e, maxWidth: e.frame.width)
            let size = e.frame.size
            let color = CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 1)
            for scale in [CGFloat(1), 2] {
                guard let fullImage = TextRasterizer.draw(box, color: color, size: size, scale: scale, inset: e.style.padding, align: e.style.textAlign, space: LoomRasterSpace.sRGB) else { return }
                let full = render(fullImage)
                let raster = TextRasterizer.raster(box, color: color, size: size, scale: scale, inset: e.style.padding, align: e.style.textAlign, space: LoomRasterSpace.sRGB)
                let id = "\(e.style.id) @\(scale)x"
                checked += 1
                guard let raster else {
                    XCTAssertTrue(full.px.allSatisfy { $0 == 0 }, "\(id): no raster but the full bitmap has ink")
                    continue
                }
                let crop = render(raster)
                XCTAssertEqual((full.w - crop.w) % 2, 0, "\(id): the horizontal crop is symmetric")
                XCTAssertEqual((full.h - crop.h) % 2, 0, "\(id): the vertical crop is symmetric")
                let cx = (full.w - crop.w) / 2, cy = (full.h - crop.h) / 2
                if crop.w < full.w || crop.h < full.h { cropped += 1 }
                area.full += full.w * full.h
                area.crop += crop.w * crop.h
                var outside = 0, mismatched = 0
                for y in 0..<full.h {
                    for x in 0..<full.w {
                        let v = full.px[y * full.w + x]
                        let inside = x >= cx && x < cx + crop.w && y >= cy && y < cy + crop.h
                        if inside {
                            if crop.px[(y - cy) * crop.w + (x - cx)] != v { mismatched += 1 }
                        } else if v != 0 {
                            outside += 1
                        }
                    }
                }
                XCTAssertEqual(outside, 0, "\(id): ink outside the crop")
                XCTAssertEqual(mismatched, 0, "\(id): cropped pixels differ")
            }
        }
        XCTAssertGreaterThanOrEqual(checked, 34)
        XCTAssertGreaterThan(cropped, 8)
        XCTAssertLessThan(area.crop, area.full)
    }

    func testTextLayerShowsTheCentredCrop() throws {
        let view = try openPage(#"VStack { Text("Popcorn").id("p") }.padding(10)"#, width: 200, height: 100, encoded: true)
        let window = RetinaTestWindow(view, style: .titled)
        defer { window.close() }
        view.updateNow()
        let l = try XCTUnwrap(view.attachmentLayer(id: "p"))
        let image = try XCTUnwrap(l.contents.map { $0 as! CGImage })
        let o = TextLayer.outset
        let full = Int(((l.bounds.height + o.height * 2) * l.contentsScale).rounded(.up))
        XCTAssertLessThan(image.height, full)
        XCTAssertEqual((full - image.height) % 2, 0)
        XCTAssertEqual(l.contentsGravity, .center)
        XCTAssertEqual(l.contentsRect, CGRect(x: 0, y: 0, width: 1, height: 1))
    }

    func testResizingDropsBoxesLaidOutAtTheOldWidth() throws {
        let doc = try Document(data: LoomCompiler.compile(#"VStack { HStack { Text("Popcorn").id("p"); Spacer() } }.padding(10)"#).encoded())
        let view = openPage(document: doc, frame: .zero)
        let e = try XCTUnwrap(view.element(id: "p"))
        let key = TextSystem.key(text: "Popcorn", like: e)
        XCTAssertTrue(view.text.cachedBoxes(key) { $0.contains { $0.width < 1 } }, "the zero-width layout made a box")
        let window = makeWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 100), style: [.titled])
        defer { window.close() }
        view.setFrameSize(NSSize(width: 300, height: 100))
        view.updateNow()
        XCTAssertFalse(view.text.cachedBoxes(key) { $0.contains { $0.width < 1 } })
        XCTAssertEqual(view.text.box(e, maxWidth: e.frame.width).lines.count, 1)
    }
}

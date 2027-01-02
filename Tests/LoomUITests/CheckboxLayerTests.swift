import CLoomMacDisplay
import LoomCompiler
import LoomCore
import LoomCoreAnimationCA
import XCTest
@testable import LoomUI

final class CheckboxLayerTests: XCTestCase {
    private func picture(_ side: Int) throws -> CGImage {
        try XCTUnwrap(LoomRaster.image(in: CGRect(x: 0, y: 0, width: side, height: side), scale: 1) { context in
            context.setFillColor(CGColor(gray: 0, alpha: 1))
            context.fill(CGRect(x: 0, y: 0, width: side, height: side))
        })
    }

    func testAnUncheckedBoxKeepsItsMarkSmallAroundAWholePixel() throws {
        for (side, on) in [(25, false), (24, false), (24, true)] {
            let box = try picture(40), tick = try picture(side)
            var theme = LoomTheme.light
            theme.images = { $0 == "box" ? box : $0 == "tick" ? tick : nil }
            let view = try rendered("VStack { Image(\"box\").checkmark(\"tick\").selected(\(on)).frame(width: 20, height: 20) }", width: 100, height: 100, theme: theme)
            let root = view.content
            let layer = try XCTUnwrap(sequence(first: root) { $0.sublayers?.first }.first { LoomMacKeptPaint($0) is CALayer })
            let mark = try XCTUnwrap(LoomMacKeptPaint(layer) as? CALayer)
            XCTAssertEqual(mark.opacity, on ? 1 : 0)
            XCTAssertNotNil(layer.contents)
            XCTAssertNotNil(mark.contents)
            XCTAssertEqual(mark.bounds, CGRect(x: 0, y: 0, width: 20, height: 20))
            XCTAssertEqual(mark.position, CGPoint(x: 10, y: 10))
            XCTAssertNil(mark.animationKeys())
            let pixel = (CGFloat(side / 2) - CGFloat(side) / 2) / mark.contentsScale
            let small = CATransform3DScale(CATransform3DMakeTranslation(pixel * 0.8, pixel * 0.8, 0), 0.2, 0.2, 1)
            for (now, then) in zip([mark.transform.m11, mark.transform.m22, mark.transform.m41, mark.transform.m42], on ? [1, 1, 0, 0] : [small.m11, small.m22, small.m41, small.m42]) {
                XCTAssertEqual(now, then, accuracy: 1e-9)
            }
        }
    }

    func testABoxWithoutAFrameGetsAPictureOfTwentyPoints() throws {
        for (size, expected) in [(CGSize.zero, CGSize(width: 20, height: 20)), (CGSize(width: 14, height: 0), CGSize(width: 14, height: 0))] {
            let name = "checkbox-size-\(size.width)"
            defer { ImageLayer.cache.remove { $0.name == name } }
            _ = ImageLayer.checkboxImage(name, Style(), FontSpec(), nil, size: size, theme: .light, scale: 1)
            let key = try XCTUnwrap(ImageLayer.cache.keys.first { $0.name == name })
            XCTAssertEqual(CGSize(width: key.width, height: key.height), expected)
        }
    }

    func testDirectPagePaintsBothPaymentChoicesAndChangesThemIndependently() throws {
        let doc = try LoomCompiler.compile("""
            state shipping = true
            state payment = true
            VStack(spacing: 10) {
                Image("icon.chatToggleUnselected").checkmark("check").selected(shipping).accessibility(role: "checkBox")
                Image("icon.chatToggleUnselected").checkmark("check").selected(payment).accessibility(role: "checkBox")
            }
            """)
        let circle = try picture(40), tick = try picture(24)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.theme.images = { $0 == "icon.chatToggleUnselected" ? circle : $0 == "check" ? tick : nil }
        context.platform.directPage = "choices"
        let app = LoomApplicationPage(id: "choices", document: doc, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 320, height: 120), trust: .app)
        app.startSources()
        let root = try XCTUnwrap(app.platformView.layer)
        for (shipping, payment) in [(true, true), (false, true), (false, false), (true, false), (true, true)] {
            app.set(["shipping": .bool(shipping), "payment": .bool(payment)])
            app.platformView.layoutSubtreeIfNeeded()
            var layers = [root], boxes = [CALayer]()
            while let layer = layers.popLast() {
                if layer.contents as AnyObject? === circle { boxes.append(layer) }
                layers += layer.sublayers ?? []
            }
            XCTAssertEqual(boxes.count, 2)
            boxes.sort { $0.convert($0.bounds, to: root).minY < $1.convert($1.bounds, to: root).minY }
            for (box, selected) in zip(boxes, [shipping, payment]) {
                let mark = try XCTUnwrap(LoomMacKeptPaint(box) as? CALayer)
                XCTAssertTrue(mark.contents as AnyObject? === tick)
                XCTAssertEqual(mark.opacity, selected ? 1 : 0)
            }
        }
    }
}

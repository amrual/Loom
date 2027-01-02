import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class RecolorSpansTests: XCTestCase {
    private let tokens = "[[\"text\": \"UQAR kfjd\", \"color\": \"text\"], [\"text\": \" ERER wxyz\", \"color\": \"secondary\"]]"
    private let fixed = "[[\"text\": \"UQAR kfjd\", \"color\": \"#ff3b30\"], [\"text\": \" ERER wxyz\", \"color\": \"#34c759\"]]"
    private let struck = "[[\"text\": \"UQAR kfjd\", \"color\": \"text\", \"strike\": true], [\"text\": \" ERER wxyz\", \"color\": \"secondary\"]]"

    private func theme(_ dark: Bool) throws -> LoomTheme {
        var theme = dark ? LoomTheme.dark : LoomTheme.light
        theme.nativeFonts["address"] = try XCTUnwrap(NSFont(name: "Menlo-Regular", size: 11))
        return theme
    }

    private func stage(_ spans: String, _ modifiers: String, dark: Bool, opacity: Double = 1, width: Int = 220) throws -> LoomMacPageView {
        let view = openPage(document: try LoomCompiler.compile("state op = \(opacity)\nVStack(align: .leading) { Text(spans: \(spans))\(modifiers).frame(width: \(width), height: 40, alignment: .topLeading).opacity(op).id(\"t\") }"), theme: try theme(dark), frame: NSRect(x: 0, y: 0, width: 240, height: 60), trust: .app)
        let window = makeWindow(view)
        addTeardownBlock { window.close() }
        view.updateNow()
        return view
    }

    private func pixels(_ view: LoomMacPageView) throws -> [UInt8] {
        let ctx = try XCTUnwrap(CGContext(data: nil, width: 480, height: 120, bitsPerComponent: 8, bytesPerRow: 1920, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.scaleBy(x: 2, y: 2)
        try XCTUnwrap(view.layer).render(in: ctx)
        return [UInt8](try XCTUnwrap(ctx.makeImage()?.dataProvider?.data) as Data)
    }

    private func pictures(_ layer: CALayer?) -> [ObjectIdentifier] {
        guard let layer else { return [] }
        return (layer.contents.map { [ObjectIdentifier($0 as AnyObject)] } ?? []) + (layer.sublayers ?? []).flatMap { pictures($0) }
    }

    private let fonts = [".font(\"address\")", ".font(size: 12)"]
    private let motions = ["", ".keyframes(scale: [1, 1], duration: 5, repeats: true)", ".keyframes(opacity: [1, 1], duration: 5, repeats: true)"]

    func testEverySpanTextShowsTheNewThemeInTheFirstFrame() throws {
        for (name, spans) in [("tokens", tokens), ("fixed", fixed), ("struck", struck)] {
            for font in fonts {
                for motion in motions {
                    for width in [220, 90] {
                        let label = "\(name) \(font) \(motion) \(width)"
                        let view = try stage(spans, font + motion, dark: false, width: width), before = try pixels(view)
                        view.replaceTheme(try theme(true))
                        let after = try pixels(view), fresh = try pixels(stage(spans, font + motion, dark: true, width: width))
                        XCTAssertEqual(after == before, after == fresh && before == fresh, label)
                        XCTAssertEqual(after, fresh, label)
                        view.replaceTheme(try theme(false))
                        XCTAssertEqual(try pixels(view), before, "back to light: " + label)
                    }
                }
            }
        }
    }

    func testAHiddenTextShownAfterTheChangeHasTheNewColours() throws {
        for font in fonts {
            let view = try stage(tokens, font, dark: false, opacity: 0)
            view.replaceTheme(try theme(true))
            view.runtime.set("op", .double(1))
            view.updateNow()
            XCTAssertEqual(try pixels(view), try pixels(stage(tokens, font, dark: true)), font)
        }
    }

    func testTextWhoseColoursStayIsNotDrawnAgain() throws {
        for font in fonts {
            for (spans, redraws) in [(fixed, false), (tokens, true)] {
                let view = try stage(spans, font, dark: false), element = try XCTUnwrap(view.element(id: "t"))
                func text(_ e: Element) -> Element? { e.kind == .text ? e : e.children.lazy.compactMap(text).first }
                let target = try XCTUnwrap(text(element)), layer = try XCTUnwrap(target.renderObject as? CALayer)
                layer.sublayers?.forEach { $0.displayIfNeeded() }
                let box = target.textLayout, before = pictures(layer)
                XCTAssertFalse(before.isEmpty, font)
                view.replaceTheme(try theme(true))
                layer.sublayers?.forEach { $0.displayIfNeeded() }
                XCTAssertEqual(pictures(target.renderObject as? CALayer) != before, redraws, "\(font) redraws \(redraws)")
                if !redraws { XCTAssertTrue(target.textLayout === box, font) }
            }
        }
    }
}

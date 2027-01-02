#if DEBUG && os(macOS)
import AppKit
import LoomCompiler
import LoomCore
import LoomCoreAnimationCA
@testable import LoomUI
import XCTest

final class RustBlurLayerTests: XCTestCase {
    private var kept: [Any] = []

    private func drawn(_ style: String, inside: String = "") throws -> [CALayer] {
        let blur = "ZStack { Text(\"Header\") }.frame(width: 80, height: 40)" + style
        let source = """
        ZStack {
            Rect().fill("#cc0000").frame(width: 120, height: 90)
            \(inside.isEmpty ? blur : "ZStack { " + blur + " }" + inside)
        }.frame(width: 160, height: 120)
        """
        return try layers(open(source))
    }

    private func open(_ source: String) throws -> LoomMacPageView {
        let view = openPage(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 160, height: 120), trust: .app)
        XCTAssertTrue(view.isLive)
        kept.append(view)
        return view
    }

    private func layers(_ view: LoomMacPageView) throws -> [CALayer] {
        func all(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(all) }
        return all(view.content)
    }

    private func blurs(_ style: String, inside: String = "") throws -> [CALayer] {
        try drawn(style, inside: inside).filter { $0.backgroundFilters?.isEmpty == false }
    }

    func testABlurIsOnTheLayerNextToWhatItBlurs() throws {
        for style in ["", ".cornerRadius(16)", ".opacity(0.6)", ".rotation(8)", ".cornerRadius(16).shadow(color: .black, radius: 8, y: 2, opacity: 0.3)", ".shadow(color: .black, radius: 8).rotation(8).opacity(0.6)"] {
            let found = try blurs(".backdrop(blur: 12, saturation: 1.8)" + style)
            XCTAssertEqual(found.count, 1, style)
            let blur = try XCTUnwrap(found.first), parent = try XCTUnwrap(blur.superlayer)
            XCTAssertEqual(blur.backgroundFilters?.count, 2, style)
            XCTAssertTrue(blur.masksToBounds, style)
            let isBehind = parent.sublayers?.prefix { $0 !== blur }.contains { $0.bounds.size == CGSize(width: 120, height: 90) }
            XCTAssertEqual(isBehind, true, style)
        }
    }

    func testABlurInAFilledElementSeesOnlyThatElement() throws {
        let parent = try XCTUnwrap(XCTUnwrap(blurs(".backdrop(blur: 12)", inside: ".frame(width: 100, height: 60).background(\"#00aa55\")").first).superlayer)
        XCTAssertEqual(parent.bounds.size, CGSize(width: 100, height: 60))
        XCTAssertNotNil(parent.backgroundColor)
        XCTAssertFalse(parent.masksToBounds)
        XCTAssertEqual(try layers(open("Text(\"Header\").blur(6)")).flatMap { $0.filters ?? [] }.map { "\(type(of: $0))" }, ["CAFilter"]); XCTAssertEqual(try layers(open("ZStack { Text(\"Header\").shadow(radius: 4, y: 3) }")).filter { $0.shadowOpacity > 0 }.count, 1, "shadow"); for moved in ["", ".offset(x: 20)", ".rotation(8)", ".scale(1.2)", ".rotation(8).offset(x: 20)"] { let found = try layers(open("ZStack { Rect().fill(\"#ff8800\").frame(width: 80, height: 50); Rect().fill(\"#0088ff\").frame(width: 80, height: 50)" + moved + ".blend(\"multiply\") }.frame(width: 160, height: 120)")).filter { $0.compositingFilter != nil }; XCTAssertEqual(found.count, 1, moved); XCTAssertEqual(found.first.flatMap { blend in blend.superlayer?.sublayers?.prefix { $0 !== blend }.isEmpty }, false, moved) }
    }

    func testAFadingBlurIsTheOneOfSwift() throws {
        let layers = try drawn(".backdrop(material: \"variableBlur\", blur: 12, fade: \"bottom\", edgeSize: 10)")
        XCTAssertEqual(layers.filter { $0.name == LoomVariableBlur.layerName }.count, 1)
        XCTAssertTrue(layers.allSatisfy { $0.backgroundFilters?.isEmpty != false })
    }

    func testALayerIsCleanBeforeAndAfterItCarriesABlur() throws {
        let source = """
        state mode = 0
        ZStack {
            Rect().fill("#cc0000").frame(width: 120, height: 90)
            if mode == 1 {
                for i in range(4) key i { ZStack {}.frame(width: 80, height: 40).backdrop(blur: 12, saturation: 1.8).cornerRadius(16).shadow(color: .black, radius: 8, opacity: 0.3).rotation(8).opacity(0.6) }
            }
            if mode == 2 {
                for i in range(4) key i { ZStack { Rect().fill("#00aa55").frame(width: 30, height: 20).cornerRadius(topLeading: 9, topTrailing: 2, bottomLeading: 0, bottomTrailing: 5) }.frame(width: 60, height: 30).background("#0033cc").cornerRadius(7).clip().border("#ffffff", 2).shadow(color: .black, radius: 3, opacity: 0.5).rotation(20).opacity(0.7) }
            }
        }.frame(width: 160, height: 120)
        """
        func look(_ layer: CALayer) -> String {
            let color = [layer.backgroundColor, layer.borderColor, layer.shadowOpacity > 0 ? layer.shadowColor : nil].map { $0?.components ?? [] }
            let shape: [Any] = [layer.bounds, layer.position, layer.cornerRadius, layer.maskedCorners.rawValue, layer.cornerCurve.rawValue, layer.borderWidth, layer.transform, layer.contentsScale]
            let rest: [Any] = [layer.opacity, layer.masksToBounds, layer.mask == nil, layer.contents == nil, layer.shadowOpacity, layer.filters?.count ?? 0, layer.backgroundFilters?.count ?? 0]
            return "\(type(of: layer)) \(color) \(shape) \(rest)"
        }
        func shown(_ mode: Int, in opened: LoomMacPageView) throws -> [CALayer] {
            opened.runtime.set("mode", .int(mode))
            opened.updateNow()
            XCTAssertTrue(opened.isLive)
            return try layers(opened)
        }
        let used = try open(source)
        for (first, second) in [(2, 1), (1, 2)] {
            let earlier = try shown(first, in: used), before = Set(earlier.map(ObjectIdentifier.init))
            kept += earlier
            let empty = try Set(shown(0, in: used).map(ObjectIdentifier.init))
            let after = try shown(second, in: used), blurs = after.filter { $0.backgroundFilters?.isEmpty == false }
            XCTAssertEqual(blurs.count, second == 1 ? 4 : 0)
            if second == 1 { XCTAssertTrue(blurs.contains { before.contains(ObjectIdentifier($0)) && !empty.contains(ObjectIdentifier($0)) }) }
            XCTAssertEqual(after.map(look), try shown(second, in: open(source)).map(look))
        }
    }
}
#endif

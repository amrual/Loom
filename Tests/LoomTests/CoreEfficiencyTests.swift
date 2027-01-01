import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class CoreEfficiencyTests: XCTestCase {
    func testKindsAndPropertiesMatchTheDocumentVocabulary() {
        XCTAssertEqual(NodeKind.allCases.filter(\.isFieldInput), [.searchField, .tokenField, .timePicker, .codeField, .keyEntry])
        XCTAssertEqual(NodeKind.allCases.filter(\.isTransparent), [.conditional, .forEach, .group, .bind])
        XCTAssertEqual(NodeKind.allCases.filter(\.isScroll), [.scroll, .hscroll])
    }

    func testStyleNamesUsePageSemantics() {
        var style = Style()
        for (name, align) in [("fill", Align.stretch), ("bottom", .end), ("middle", .center), ("natural", .start), ("top", .start)] {
            style.apply(.textAlign, .string(name))
            XCTAssertEqual(style.textAlign, align)
            XCTAssertEqual(style.naturalTextAlignment, name == "natural")
        }
        for (name, direction) in [("ltr", 1), ("rightToLeft", 2), ("automatic", 0)] {
            style.apply(.layoutDirection, .string(name))
            XCTAssertEqual(style.layoutDirection, UInt8(direction))
        }
        XCTAssertEqual(Style.length("fill"), .infinity)
        XCTAssertEqual(Style.length(.double(-.infinity)), -1e7)
        XCTAssertNil(Style.finite(.double(.infinity)))
        XCTAssertEqual(DropKinds.parse("files, images"), 3)
        XCTAssertEqual(DropKinds.parse(.list(["file", "string", 42])), 5)
        XCTAssertEqual(DropKinds.parse(.list(["file,image"])), 7)
        for (k, v) in [(PropKey.opacity, Value.double(.nan)), (.scaleY, .double(.infinity)), (.maxValue, .double(.infinity)), (.kerning, -230), (.longPressDelay, 20), (.dragThreshold, -3), (.zIndex, .double(.nan)), (.fontSize, 2000), (.firstLineIndent, -4), (.padding, 8), (.paddingH, 4), (.paddingTop, .double(.nan))] { style.apply(k, v) }
        XCTAssertTrue(style.opacity == 1 && style.scaleY == 1 && style.maxValue == .infinity && style.kerning == -100 && style.longPressDelay == 10 && style.dragThreshold == 0 && style.zIndex == 1000 && style.font.size == 1000 && style.firstLineIndent == 0 && style.padding == Insets(top: 0, leading: 4, bottom: 8, trailing: 4))
        for (k, v) in [(PropKey.opacity, Value.double(0)), (.maxValue, .double(.nan)), (.longPressDelay, .double(.nan)), (.zIndex, .null), (.fontSize, .double(.nan))] { style.apply(k, v) }
        XCTAssertTrue(style.opacity == 0 && style.maxValue == 1 && style.longPressDelay == nil && style.zIndex == 0 && style.font.size == nil)
        XCTAssertEqual(["default", "rounded", "serif", "mono", "monospaced", "app", "x"].map { FontSpec.designCode(.string($0)) }, [1, 2, 3, 4, 4, 5, 0])
        XCTAssertEqual(["middle", "head", "start", "balance", "clip", "tail"].map { var s = Style(); s.apply(.truncation, .string($0)); return s.truncation }, [1, 2, 2, 3, 4, 0] as [UInt8])
        XCTAssertEqual(["textMorph", "", "morph"].map { var s = Style(); s.apply(.contentTransition, .string($0)); return "\(s.morphsText),\(s.keepsShownText)" }, ["true,true", "false,true", "false,false"])
        for (k, v) in [(PropKey.monospaced, "digits"), (.strikeStyle, "legacy"), (.selectable, "all"), (.renderingMode, "original"), (.hitShape, "circle"), (.stripWheel, "pass")] { style.apply(k, .string(v)) }
        XCTAssertTrue(style.font.digits == true && style.font.monospaced == false && style.legacyStrike && style.selectWhole && style.originalColors && style.roundHit && style.stripPassesWheel)
    }

    func testElementTraitsFollowDirectionAndStyleChanges() {
        let e = Element(node: 0, kind: .zstack)
        XCTAssertFalse(e.needsLayer)
        e.storedStyle.background = .token("card")
        XCTAssertTrue(e.needsLayer)
        e.storedStyle.anchor = .string("bottomLeading")
        XCTAssertEqual(e.style.transformAnchor, CGPoint(x: 0, y: 1))
        e.storedDirection = Element.directionRTL
        XCTAssertEqual(e.style.transformAnchor, CGPoint(x: 1, y: 1))
        let slider = Element(node: 1, kind: .slider)
        slider.storedDirection = Element.directionRTL
        XCTAssertTrue(slider.insetsLayer)
        XCTAssertTrue(slider.style.flipsForRightToLeft)
        slider.storedStyle.vertical = true
        XCTAssertFalse(slider.style.flipsForRightToLeft)
        XCTAssertFalse(slider.insetsLayer)
    }

    func testColourParsingKeepsItsResults() {
        XCTAssertEqual(ColorRef(string: "accent"), .token("accent"))
        XCTAssertEqual(ColorRef(string: "#ff0000"), .rgba(0xff0000ff))
        XCTAssertEqual(ColorRef(string: "#ff0000@0.5"), .rgba(0xff000080))
        XCTAssertEqual(ColorRef(string: "accent@0.5"), .alpha(.token("accent"), 0.5))
        XCTAssertEqual(ColorRef(string: "#fff|#000"), .themed(.rgba(0xffffffff), .rgba(0x000000ff)))
        XCTAssertEqual(ColorRef(string: "accent@0.5|text"), .themed(.alpha(.token("accent"), 0.5), .token("text")))
        XCTAssertNil(ColorRef(string: "a|b|c"))
        XCTAssertNil(ColorRef(string: "a@x"))
        XCTAssertNil(ColorRef(string: "|a"))
        XCTAssertNil(ColorRef(string: "clear"))
        XCTAssertEqual(ColorRef(string: "é|ü@1"), .themed(.token("é"), .token("ü")))
    }

    func testFullListWalkKeepsOffsetsAndEstimate() throws {
        let rt = try loomRuntime("""
        state n = 50
        ScrollView {
            List(spacing: 2) {
                for i in range(n) { Text("row \\(i)").frame(height: i % 2 == 0 ? 20 : 30) }
            }
        }
        """)
        let fe = try XCTUnwrap(rt.lazyForEaches.first)
        for i in 0..<5 { rt.realize(fe, row: i) }
        final class M: TextMeasurer {
            func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize { CGSize(width: 40, height: 17) }
            func imageSize(_ element: Element) -> CGSize { .zero }
        }
        let le = LoomHostLayout(measurer: M())
        le.placePage(rt, in: CGSize(width: 300, height: 400), realizedRowsOnly: true)
        XCTAssertEqual(Array(fe.rowOffsets.prefix(6)), [0, 22, 54, 76, 108, 130])
        XCTAssertEqual(fe.rowOffsets[49], 130 + 44 * 22)
        XCTAssertTrue(fe.offsetsValid)
    }
}

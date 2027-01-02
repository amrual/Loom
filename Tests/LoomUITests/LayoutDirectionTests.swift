import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
import LoomNavigation
@_spi(LoomTools) @testable import LoomUI

final class LayoutDirectionTests: LoomUITestCase {
    override func tearDown() {
        LoomMacPageView.setInterfaceRightToLeft(false)
        super.tearDown()
    }

    private func view(_ source: String, width: CGFloat = 100, height: CGFloat = 60, rtl: Bool) throws -> LoomMacPageView {
        let view = try openPage(source, width: width, height: height, encoded: true)
        if rtl { view.userInterfaceLayoutDirection = .rightToLeft }
        keepWindow(view, deferred: true)
        view.updateNow()
        return view
    }

    private func minX(_ view: LoomMacPageView, _ id: String) throws -> CGFloat {
        view.rect(of: try XCTUnwrap(view.element(id: id), id)).minX
    }

    private let row = """
    VStack(alignment: .leading, spacing: 0) {
        HStack(spacing: 4) {
            Rect().fill("red").frame(width: 20, height: 10).id("a")
            Rect().fill("blue").frame(width: 30, height: 10).id("b")
        }.padding(leading: 6).id("row")
        Rect().fill("green").frame(width: 10, height: 10).margin(leading: 3).id("m")
        Spacer()
    }
    """

    func testTheStageTurnsBothKindsOfPages() throws {
        let direct = LoomApplicationPage(id: "turn", document: try LoomCompiler.compile(row, trust: .app), context: LoomUIContext(theme: .light, localize: { $0 }),
                                         initialState: [:], frame: CGRect(x: 0, y: 0, width: 100, height: 60), trust: .app)
        direct.startSources()
        let pages: [any LoomPageView] = [direct.platformView, try view(row, rtl: false)]
        XCTAssertFalse(pages[0] is LoomMacPageView)
        for (rightToLeft, x) in [(true, 74), (false, 6)] as [(Bool, CGFloat)] {
            LoomNavigationStage.turnPages(rightToLeft: rightToLeft)
            XCTAssertEqual(LoomNavigationStage.rightToLeft, rightToLeft)
            for page in pages {
                page.updateNow()
                XCTAssertEqual(page.pageRect(id: "a")?.minX, x)
            }
        }
    }

    func testTextAlignsToTheTrailingEdgeAndNaturalTextKeepsItsDirection() throws {
        let source = """
        VStack(spacing: 0) {
            Text("Hello").fillWidth().id("t")
            Text("Hello").textAlign(.natural).fillWidth().id("n")
            Text("Hello").textAlign(.center).fillWidth().id("c")
        }
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.element(id: "t")).style.textAlign, .start)
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try XCTUnwrap(rtl.element(id: "t")).style.textAlign, .end)
        XCTAssertEqual(try XCTUnwrap(rtl.element(id: "n")).style.textAlign, .start)
        XCTAssertEqual(try XCTUnwrap(rtl.element(id: "c")).style.textAlign, .center)
    }

    func testOffsetsMirrorAndFlippedImagesMirrorOnlyInRightToLeft() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill("red").frame(width: 20, height: 10).offset(x: 7).id("o")
            Rect().fill("blue").frame(width: 20, height: 10).flipsForRightToLeft().id("f")
            Rect().fill("blue").frame(width: 20, height: 10).id("plain")
        }
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.attachmentLayers(id: "o").first).transform.m41, 7)
        XCTAssertEqual(try XCTUnwrap(ltr.attachmentLayers(id: "f").first).transform.m11, 1)
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "o").first).transform.m41, -7)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "f").first).transform.m11, -1)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "plain").first).transform.m11, 1)
    }

    func testFlippedViewsMirrorInsideListRows() throws {
        let source = """
        List {
            HStack {
                Rect().fill("blue").frame(width: 20, height: 10).flipsForRightToLeft().id("f")
            }
        }
        """
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "f").first).transform.m11, -1)
    }

    func testNamedAnchorsMirrorInRightToLeft() throws {
        let source = """
        state kept = false
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill("red").frame(width: 40, height: 10).anchor(.leading).scale(x: 0.5).id("leading")
            Rect().fill("blue").frame(width: 40, height: 10).anchor(.topTrailing).scale(x: 0.5).id("trailing")
            Rect().fill("green").frame(width: 40, height: 10).anchor(x: 0, y: 0.5).id("point")
        }.frame(width: 100).layoutDirection(kept ? .leftToRight : .rightToLeft)
        """
        let live = try view(source, rtl: true)
        for kept in [false, true, false] {
            live.runtime.set("kept", .bool(kept))
            live.updateNow()
            for (id, expected) in [("leading", CGFloat(kept ? 0 : 1)), ("trailing", kept ? 1 : 0), ("point", 0)] {
                let layer = try XCTUnwrap(live.attachmentLayers(id: id).first)
                XCTAssertEqual(layer.anchorPoint.x, expected, "\(id), kept \(kept)")
                XCTAssertEqual(try XCTUnwrap(layer.superlayer).convert(layer.position, to: live.layer).x - layer.anchorPoint.x * layer.bounds.width, kept ? 0 : 60, "\(id), kept \(kept)")
            }
        }
    }

    func testPaddedLeafContentKeepsItsInsetOnTheLeadingSide() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 0) {
                Divider().padding(trailing: 10).frame(width: 30, height: 4).id("d")
                Spacer()
            }
        }
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.attachmentLayers(id: "d").first).frame.minX, 0)
        let rtl = try view(source, rtl: true)
        let divider = try XCTUnwrap(rtl.element(id: "d"))
        XCTAssertEqual(divider.frame.minX, 70)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "d").first.map { $0.convert($0.bounds, to: rtl.layer) }).minX, 80)
        XCTAssertEqual(divider.style.padding, Insets(leading: 10))
        XCTAssertEqual(divider.style.logicalPadding, Insets(trailing: 10))
    }

    func testPerSideBordersKeepTheirLeadingAndTrailingSides() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            Rect().frame(width: 30, height: 10).border(.red, leading: 2).id("q")
            Rect().frame(width: 30, height: 10).border(.red, leading: 2).flipsForRightToLeft().id("f")
        }
        """
        func bar(_ view: LoomMacPageView, _ id: String) throws -> CGRect {
            let layer = try XCTUnwrap(view.attachmentLayers(id: id).first)
            let rect = try XCTUnwrap(view.pageRect(id: id))
            return (layer.sublayers?.first?.frame ?? layer.convert(layer.bounds, to: view.layer)).offsetBy(dx: -rect.minX, dy: -rect.minY)
        }
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try bar(ltr, "q"), CGRect(x: 0, y: 0, width: 2, height: 10))
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try bar(rtl, "q"), CGRect(x: 28, y: 0, width: 2, height: 10))
        XCTAssertEqual(try bar(rtl, "f"), CGRect(x: 0, y: 0, width: 2, height: 10))
    }

    func testTogglesMirrorTheirKnobInRightToLeft() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            Toggle(value: true).id("t")
            Toggle(value: true).layoutDirection(.leftToRight).id("kept")
        }
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.attachmentLayers(id: "t").first).transform.m11, 1)
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "t").first).transform.m11, -1)
        XCTAssertEqual(try XCTUnwrap(rtl.attachmentLayers(id: "kept").first).transform.m11, 1)
    }

    func testNamedCornersKeepTheirLeadingAndTrailingSides() throws {
        let source = """
        VStack(alignment: .leading, spacing: 0) {
            Rect().fill("blue").frame(width: 30, height: 20).cornerRadius(bottomLeading: 4).id("c")
            Rect().fill("blue").frame(width: 30, height: 20).cornerRadius(bottomLeading: 4).flipsForRightToLeft().id("f")
        }
        """
        func corners(_ view: LoomMacPageView, _ id: String) throws -> CACornerMask {
            let layer = try XCTUnwrap(view.attachmentLayers(id: id).first)
            return (layer.sublayers?.first ?? layer).maskedCorners
        }
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try corners(ltr, "c"), .layerMinXMaxYCorner)
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try corners(rtl, "c"), .layerMaxXMaxYCorner)
        XCTAssertEqual(try corners(rtl, "f"), .layerMinXMaxYCorner)
    }

    func testDocumentsReadTheDirection() throws {
        let source = """
        VStack { Text(env.rtl ? "right" : "left").id("t") }
        """
        let ltr = try view(source, rtl: false)
        XCTAssertEqual(try XCTUnwrap(ltr.element(id: "t")).style.text, "left")
        let rtl = try view(source, rtl: true)
        XCTAssertEqual(try XCTUnwrap(rtl.element(id: "t")).style.text, "right")
    }

    func testHorizontalScrollOffsetsAndEdgesFollowTheLeadingEdge() throws {
        let source = """
        import scroll
        state y = -1
        state g = null
        ScrollView(.horizontal, offset: $y) {
            HStack(spacing: 0) {
                Rect().fill("red").frame(width: 100, height: 10).id("first")
                Rect().fill("blue").frame(width: 40, height: 10).id("second")
                Rect().fill("red").frame(width: 160, height: 10)
            }
        }.frame(width: 100, height: 10).geometry($g).id("s")
        on edge(name) { scroll.to("s", name, false) }
        on item(name) { scroll.to("second", name, false) }
        on by(points) { scroll.by("s", points, false) }
        """
        for rtl in [false, true] {
            let view = try view(source, rtl: rtl)
            let scroll = try XCTUnwrap(view.element(id: "s"))
            func check(_ leading: CGFloat, _ message: String, line: UInt = #line) {
                view.updateNow()
                XCTAssertEqual(scroll.scrollOffset.x, rtl ? 200 - leading : leading, "\(message), rtl \(rtl)", line: line)
                XCTAssertEqual(view.runtime.value(of: "y")?.asDouble, Double(leading), "\(message), rtl \(rtl)", line: line)
                guard case let .record(geometry)? = view.runtime.value(of: "g") else { return XCTFail("no geometry", line: line) }
                XCTAssertEqual(geometry["x"]?.asDouble, Double(leading), "\(message), rtl \(rtl)", line: line)
                XCTAssertEqual(geometry["fromTrailing"]?.asDouble, Double(200 - leading), "\(message), rtl \(rtl)", line: line)
            }
            check(0, "at rest")
            view.handle("edge", [.string("trailing")])
            check(200, "trailing edge")
            view.handle("by", [.int(-50)])
            check(150, "back by 50")
            view.handle("edge", [.string("leading")])
            check(0, "leading edge")
            view.handle("item", [.string("leading")])
            check(100, "leading item")
            view.handle("item", [.string("trailing")])
            check(40, "trailing item")
        }
    }

    func testInterfaceDirectionSwitchesLiveViewsAndBack() throws {
        let live = try view(row, rtl: false)
        XCTAssertEqual(try minX(live, "a"), 6)
        LoomMacPageView.setInterfaceRightToLeft(true)
        XCTAssertEqual(live.userInterfaceLayoutDirection, .rightToLeft)
        XCTAssertEqual(try minX(live, "a"), 74)
        XCTAssertEqual(try minX(live, "m"), 87)
        LoomMacPageView.setInterfaceRightToLeft(false)
        XCTAssertEqual(try minX(live, "a"), 6)
        XCTAssertEqual(try minX(live, "m"), 3)
        XCTAssertFalse(try XCTUnwrap(live.element(id: "a")).mirroredInParent)
    }

    func testDragAndSwipeReportLogicalDirection() throws {
        let source = """
        state moved = 0.0
        state grab = 0.0
        VStack(spacing: 0) {
            Rect().fill("red").frame(width: 100, height: 60).onDrag { moved = dx; grab = x }.id("pad")
        }
        """
        for rtl in [false, true] {
            let v = try view(source, rtl: rtl)
            let r = v.rect(of: try XCTUnwrap(v.element(id: "pad")))
            v.mouseDown(with: event(v, .leftMouseDown, CGPoint(x: r.minX + 10, y: r.midY)))
            let point = CGPoint(x: r.minX + 30, y: r.midY)
            XCTAssertTrue(v.pointer(6, at: point, window: point, flags: 0, [.double(v.dragThreshold)]))
            XCTAssertEqual(v.runtime.value(of: "moved")?.asDouble, rtl ? -20 : 20)
            XCTAssertEqual(v.runtime.value(of: "grab")?.asDouble, rtl ? 90 : 10)
        }
    }

    func testPlainLeftToRightLayoutLeavesDirectionBitsClear() throws {
        let ltr = try view(row, rtl: false)
        var marked = 0
        func walk(_ e: Element) {
            if e.storedDirection != 0 { marked += 1 }
            e.children.forEach(walk)
        }
        walk(ltr.tree)
        XCTAssertEqual(marked, 0)
        XCTAssertFalse(ltr.isRightToLeftLayout)
    }
}

import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomCoreAnimationCA
@_spi(LoomTools) @testable import LoomUI

final class MediaGridZoomTests: LoomUITestCase {
    private func items(_ count: Int, video: Bool = false) -> Value {
        .list((0..<count).map { .record(["id": .int($0), "video": .bool(video && $0 % 2 == 0)]) })
    }

    private func make(_ source: String, count: Int = 24, width: CGFloat = 360, height: CGFloat = 360, video: Bool = false) throws -> LoomMacPageView {
        let view = try openPage(source, width: width, height: height, encoded: true)
        let window = keepWindow(view)
        window.orderFrontRegardless()
        view.runtime.set("items", items(count, video: video))
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private let zoom = """
    state items = []
    state clipPhoto = false
    state columns = 3
    ScrollView {
        LazyGrid(columns: columns, spacing: 2) {
            for it in items key it.id {
                ZStack {
                    Rect().fill("#3366cc").fillWidth().fillHeight().clip(clipPhoto).id("photo\\(it.id)")
                    Rect().fill("#ffffff").frame(width: 18, height: 10).margin(4)
                }.frame(width: "100%").aspect(1).cornerRadius(columns < 4 ? 8 : 2).clip().animation(.snappy).id("c\\(it.id)")
            }
        }
    }
    """

    func testOffscreenTilesDoNotAnimateAZoom() throws {
        let view = try make(zoom, count: 60, height: 160)
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 400)
        view.updateNow()
        CATransaction.flush()
        guard let hidden = view.mountedLayer("c0") else { return }
        view.runtime.set("columns", .int(6), animation: 0.3)
        view.updateNow()
        if hidden.superlayer != nil, hidden.frame.maxY < scroll.scrollOffset.y - 20 {
            XCTAssertNil(hidden.animation(forKey: "transform"))
            XCTAssertNil(hidden.animation(forKey: "bounds"))
        }
    }

    private func makeView(_ source: String, state: [String: Value] = [:], width: CGFloat = 360, height: CGFloat = 360, dark: Bool = false) throws -> LoomMacPageView {
        let doc = try LoomCompiler.compile(source)
        let view = openPage(
            document: try Document(data: doc.encoded()),
            context: LoomUIContext(theme: dark ? .dark : .light, localize: { $0 }),
            frame: NSRect(x: 0, y: 0, width: width, height: height)
        )
        let window = keepWindow(view)
        window.orderFrontRegardless()
        for (k, v) in state { view.runtime.set(k, v) }
        view.updateNow()
        CATransaction.flush()
        return view
    }

    func testRandomizedColumnZoomAndScrollMatchesFreshRender() throws {
        let source = """
        state items = []
        state columns = 6
        state rounded = false
        state showBadge = true
        ScrollView {
            LazyGrid(columns: columns, spacing: 2) {
                for it in items key it.id {
                    if it.head {
                        Text("Section \\(it.id)").font(size: 13).padding(h: 8, v: 4).section().id("h\\(it.id)")
                    } else {
                        ZStack(align: .bottomTrailing) {
                            ZStack {
                                Rect().fill(it.color).fillWidth().fillHeight()
                            }.fillWidth().fillHeight().cornerRadius(rounded ? 6 : 0).clip()
                            if showBadge && it.video {
                                HStack(spacing: 2) {
                                    Rect().fill("#ffffff").frame(width: 6, height: 6)
                                    Text("0:44").font(size: 9).foreground("#ffffff")
                                }.padding(h: 3, v: 1).background("#000000@0.55").cornerRadius(3).margin(3)
                            }
                        }.frame(width: "100%").aspect(1).cornerRadius(rounded ? 6 : 0).clip().id("c\\(it.id)")
                    }
                }
            }
        }
        """
        let colors = ["#3366cc", "#cc5533", "#339966", "#8844aa"]
        let list = Value.list((0..<120).map { i in
            Value.record([
                "id": .int(i),
                "head": .bool(i % 30 == 0),
                "video": .bool(i % 4 == 1),
                "color": .string(colors[i % colors.count])
            ])
        })
        let view = try makeView(source, state: ["items": list], width: 320, height: 240)
        var rng: UInt64 = 0x5eed_1234_9876_5432
        func next(_ upper: Int) -> Int {
            rng = rng &* 6364136223846793005 &+ 1442695040888963407
            return Int((rng >> 33) % UInt64(upper))
        }
        let colChoices = [3, 4, 6, 8, 10, 14]
        for step in 0..<24 {
            let cols = colChoices[next(colChoices.count)]
            let rounded = next(2) == 0
            let showBadge = next(2) == 0
            view.runtime.set("columns", .int(cols))
            view.runtime.set("rounded", .bool(rounded))
            view.runtime.set("showBadge", .bool(showBadge))
            view.updateNow()
            if let scroll = view.firstScroll() {
                let targetY = min(CGFloat(next(300)), scroll.maxScrollOffset)
                view.scroll(scroll, by: targetY - scroll.scrollOffset.y)
                view.updateNow()
            }
            CATransaction.flush()
            let state: [String: Value] = [
                "items": list,
                "columns": .int(cols),
                "rounded": .bool(rounded),
                "showBadge": .bool(showBadge)
            ]
            let fresh = try makeView(source, state: state, width: 320, height: 240)
            if let scroll = view.firstScroll(), let freshScroll = fresh.firstScroll() {
                fresh.scroll(freshScroll, by: scroll.scrollOffset.y)
                fresh.updateNow()
                CATransaction.flush()
            }
            let live = try pixels(view), cold = try pixels(fresh)
            XCTAssertEqual(live.count, cold.count)
            if live != cold {
                let largest = zip(live, cold).lazy.map { abs(Int($0) - Int($1)) }.max() ?? 0
                XCTAssertLessThanOrEqual(largest, 16, "step \(step) cols=\(cols) rounded=\(rounded) badge=\(showBadge)")
            }
            if let fe = view.runtime.lazyForEaches.first, let freshFe = fresh.runtime.lazyForEaches.first {
                for rowIndex in 0..<fe.rowCount {
                    guard let liveRow = fe.lazyRows?[rowIndex], let coldRow = freshFe.lazyRows?[rowIndex],
                          let liveTile = liveRow.layoutChildren.first, let coldTile = coldRow.layoutChildren.first else { continue }
                    XCTAssertEqual(liveTile.frame, coldTile.frame, "step \(step) row \(rowIndex)")
                }
            }
        }
    }

    func testCornerOnlyAndBoxShapeFastPathRespectsDynamicEffects() throws {
        let source = """
        state radius = 0
        state shaped = false
        state angle = 0.0
        state op = 1.0
        HStack(spacing: 4) {
            ZStack {
                Rect().fill("#3366cc").frame(width: 30, height: 30)
            }
            .frame(width: 44, height: 44)
            .cornerRadius(radius)
            .rotation(angle)
            .opacity(op)
            .id("plainBox")
            ZStack {
                Rect().fill("#cc5533").frame(width: 30, height: 30)
            }
            .frame(width: 44, height: 44)
            .background("#228855")
            .cornerRadius(topLeading: shaped ? 14 : 0, topTrailing: shaped ? 2 : 0, bottomTrailing: shaped ? 14 : 0, bottomLeading: shaped ? 2 : 0)
            .clip()
            .id("shapedBox")
        }.frame(width: 100, height: 60).background("#111111")
        """
        let view = try makeView(source, width: 100, height: 60)
        let states: [[String: Value]] = [
            ["radius": .double(8)],
            ["radius": .double(12), "shaped": .bool(true)],
            ["radius": .double(6), "shaped": .bool(false), "angle": .double(15)],
            ["radius": .double(6), "shaped": .bool(true), "angle": .double(0), "op": .double(0.4)],
            ["radius": .double(0), "shaped": .bool(false), "angle": .double(0), "op": .double(1.0)]
        ]
        for (i, state) in states.enumerated() {
            for (k, v) in state { view.runtime.set(k, v) }
            view.updateNow()
            CATransaction.flush()
            let fresh = try makeView(source, state: state, width: 100, height: 60)
            XCTAssertEqual(try pixels(view), try pixels(fresh), "step \(i)")
        }
    }

}

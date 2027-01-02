import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class ElasticTabBarTests: LoomUITestCase {
    override func setUpWithError() throws {
        LoomTabGroup.install()
        LoomTabGroup.reduceMotion = { false }
        LoomTabGroup.lensEnabled = { true }
    }

    override func tearDown() {
        LoomTabGroup.reduceMotion = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
        LoomTabGroup.lensEnabled = { !NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency }
        super.tearDown()
    }

    private func view(_ body: String, state: String = "", height: CGFloat = 300) throws -> LoomMacPageView {
        let source = state + "\nZStack(alignment: .topLeading) {\n" + body + "\n}.frame(width: 400, height: \(Int(height)))"
        return openPage(document: try Document(data: LoomCompiler.compile(source).encoded()), theme: LoomTheme.light,
                        frame: NSRect(x: 0, y: 0, width: 400, height: height))
    }

    private func show(_ view: LoomMacPageView) {
        keepWindow(view)
    }

    private func spin() { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.2)) }

    private func element(_ view: LoomMacPageView, id: String) -> Element? { view.tree.descendant(id: id) }

    private func bytes(_ contents: Any?) throws -> (width: Int, height: Int, data: [UInt8]) {
        let object = try XCTUnwrap(contents as AnyObject?)
        let image: CGImage
        if let surface = contents as? IOSurface {
            let picture = CIImage(ioSurface: surface)
            image = try XCTUnwrap(CIContext(options: [.workingColorSpace: NSNull()]).createCGImage(picture, from: picture.extent))
        } else {
            XCTAssertEqual(CFGetTypeID(object), CGImage.typeID)
            image = object as! CGImage
        }
        var data = [UInt8](repeating: 0, count: image.width * image.height * 4)
        let context = try XCTUnwrap(CGContext(data: &data, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: image.width * 4,
                                              space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        return (image.width, image.height, data)
    }

    private func elasticTabs(icons: Bool = false, selects: Bool = false, reorder: Bool = false, fill: String = "#808080", flips: Bool = false, selectedInk: String = "accent") throws -> LoomMacPageView {
        let shape = flips ? ##"Rect().fill("#000000").frame(width: 10, height: 20).margin(leading: i == 2 && flip ? 10 : 0)"## : "Rect().fill(\"\(fill)\").frame(width: 20, height: 20)"
        let icon = "ZStack(alignment: .topLeading) { \(shape) }.frame(width: 20, height: 20).margin(leading: 39, top: 10).background(\"#00000000\").id(\"tabs.icon.\" + str(i))"
        let view = try view("""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                for i in range(4) key i {
                    ZStack(alignment: .topLeading) { \(icons ? icon : "") }.frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4).background("#00000000").id("tabs.item." + str(i))
                        .accessibility(str(i), role: "radioButton", value: i == \(selects ? "group.selected" : "0"))
                }
            }.id("tabs.items").frame(width: 400, height: 48).background("#00000000")
        }.id("tabs").frame(width: 400, height: 48).glass(radius: 24).margin(leading: 0, top: 100).accessibility("Tabs", role: "tabGroup")
        """, state: """
        meta tabGroup = "tabs"
        meta tabGroupState = "group"
        meta tabGroupElasticSelection = true
        \(icons ? "meta tabGroupInk = \"text\"\nmeta tabGroupSelectedInk = \"\(selectedInk)\"" : "")
        state flip = false
        state group = ["selected": 0, "reorder": \(reorder), "hidden": false]
        \(selects ? "on tabSelect(index, dragged) { group = [\"selected\": index, \"reorder\": false, \"hidden\": false] }" : "")
        """, height: 200)
        show(view)
        view.updateNow()
        spin()
        return view
    }

    private func mouse(_ view: LoomMacPageView, _ type: NSEvent.EventType, _ x: CGFloat) throws -> NSEvent {
        try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(NSPoint(x: x, y: 124), to: nil), modifierFlags: [], timestamp: 0, windowNumber: view.window?.windowNumber ?? 0,
                                         context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
    }

    private func mounted(_ view: LoomMacPageView) -> MountedTabs { MountedTabs(view: view, ids: (0 ..< 4).map { "tabs.item.\($0)" }) }

    private func barRow(_ view: LoomMacPageView) throws -> [[Int]] {
        let picture = try bytes(XCTUnwrap(view.snapshotImage(scale: 2))), row = picture.height * 124 / 200 * picture.width * 4
        return (0..<picture.width).map { x in picture.data[(row + x * 4)..<(row + x * 4 + 4)].map(Int.init) }
    }

    private func isBetweenTheInks(_ pixel: [Int]) -> Bool {
        pixel[3] == 255 && abs(pixel[0] * 204 - pixel[2] * 36) < 1500 && abs(pixel[1] * 204 - pixel[2] * 129) < 1500
    }

    func testAnElasticBarRecolorsTheIconsUnderTheLensAndMovesInWholePoints() throws {
        let view = try elasticTabs(icons: true), tabs = mounted(view)
        view.mouseDown(with: try mouse(view, .leftMouseDown, 53))
        view.mouseDragged(with: try mouse(view, .leftMouseDragged, 60))
        let held = try XCTUnwrap(tabs.marker)
        view.mouseDragged(with: try mouse(view, .leftMouseDragged, 60.4))
        XCTAssertEqual(tabs.marker, held)
        view.mouseDragged(with: try mouse(view, .leftMouseDragged, 61))
        XCTAssertNotEqual(tabs.marker, held)
        let row = try barRow(view)
        XCTAssertEqual(row[106], [36, 129, 204, 255])
        for x in [151, 249, 347] { XCTAssertEqual(row[x * 2], [0, 0, 0, 255]) }
        view.dropPress()
        for _ in 0..<6 { spin() }
        let rest = try barRow(view)
        XCTAssertEqual(rest[106], [36, 129, 204, 255])
        for x in [151, 249, 347] { XCTAssertEqual(rest[x * 2], [0, 0, 0, 255]) }
    }

    func testATranslucentSelectedInkIsAloneUnderTheLens() throws {
        let view = try elasticTabs(icons: true, fill: "#80808080", selectedInk: "#2481cc80")
        for _ in 0..<4 { spin() }
        let row = try barRow(view)
        func check(_ x: Int, _ ink: [Double], _ alpha: Double) {
            let before = row[(x - 17) * 2], after = row[(x + 17) * 2], found = row[x * 2]
            XCTAssertEqual(found[3], 255, "x \(x)")
            for part in 0..<3 {
                XCTAssertLessThanOrEqual(abs(before[part] - after[part]), 2, "x \(x) \(before) \(after)")
                let back = Double(before[part] + after[part]) / 2, wanted = ink[part] * alpha + back * (1 - alpha)
                XCTAssertLessThanOrEqual(abs(Double(found[part]) - wanted), 2, "x \(x) \(found) \(before)")
            }
        }
        check(53, [36, 129, 204], 0.25)
        for x in [151, 249, 347] { check(x, [0, 0, 0], 0.5) }
    }

    func testANewTabTurnsBlueOnlyUnderTheMovingLens() throws {
        let view = try elasticTabs(icons: true, selects: true), tabs = mounted(view)
        for _ in 0..<4 { spin() }
        func blue() throws -> [Int] {
            let row = try barRow(view)
            for icon in 0..<4 {
                for x in (46 + 98 * icon)..<(60 + 98 * icon) { XCTAssertTrue(isBetweenTheInks(row[x * 2 + 1]), "x \(x) \(row[x * 2 + 1])") }
            }
            return (0..<400).filter { row[$0 * 2 + 1][3] > 0 && row[$0 * 2 + 1][2] - row[$0 * 2 + 1][0] > 80 }
        }
        XCTAssertEqual(try blue(), Array(43..<63))
        for turn in 0..<6 {
            let goal = turn % 2 == 0 ? 3 : 0, x = CGFloat(53 + 98 * goal)
            view.mouseDown(with: try mouse(view, .leftMouseDown, x))
            view.mouseUp(with: try mouse(view, .leftMouseUp, x))
            var seen: [Int] = [], moved = 0, last = tabs.marker
            for step in 0..<400 {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.003))
                let xs = try blue(), marker = tabs.marker
                defer { last = marker }
                guard let first = xs.first, let end = xs.last else { continue }
                XCTAssertLessThan(end - first, 150, "turn \(turn) step \(step) blue \(first)...\(end)")
                let tab = (first + end) / 2 / 100
                if seen.last != tab { seen.append(tab) }
                if marker != last { moved += 1 } else if tab == goal { break }
            }
            XCTAssertGreaterThan(moved, 3)
            XCTAssertEqual(seen.first, 3 - goal)
            XCTAssertEqual(seen.last, goal)
            XCTAssertEqual(seen, goal == 3 ? seen.sorted() : seen.sorted(by: >))
            for _ in 0..<3 { spin() }
            XCTAssertEqual(try blue(), Array((43 + 98 * goal)..<(63 + 98 * goal)), "turn \(turn)")
        }
    }

    func testTheLiftedLensDrawsTheTabsInsideItAboveThem() throws {
        for glass in [false, true] {
            let tabs = """
            ZStack(alignment: .topLeading) {
                ZStack(alignment: .topLeading) {
                    for i in range(4) key i {
                        ZStack(alignment: .topLeading) {
                            Rect().fill("#ff0000").frame(width: 20, height: 20).offset(x: 39, y: 10)
                        }.frame(width: 98, height: 40).margin(leading: 4 + i * 98, top: 4).background("#00000000").id("tabs.item." + str(i))
                            .accessibility(str(i), role: "radioButton", value: i == 0)
                    }
                }.id("tabs.items").frame(width: 400, height: 48).background("#00000000")
            }.id("tabs").frame(width: 400, height: 48)\(glass ? ".glass(radius: 24)" : ".background(\"#00000000\")").margin(leading: 0, top: 100).accessibility("Tabs", role: "tabGroup")
            """
            let view = try view(tabs, state: "meta tabGroup = \"tabs\"\nmeta tabGroupState = \"group\"\nstate group = [\"selected\": 0, \"reorder\": false, \"hidden\": false]", height: 200)
            show(view)
            view.updateNow()
            spin()
            let shown = mounted(view)
            func pixel(_ x: CGFloat, _ y: CGFloat) throws -> [Int] {
                let picture = try bytes(XCTUnwrap(view.snapshotImage(scale: 2))), i = (Int(y * 2) * picture.width + Int(x * 2)) * 4
                return picture.data[i..<i + 4].map(Int.init)
            }
            let above = try pixel(53, 98), below = try pixel(53, 150), beside = try pixel(120, 98), edge = try pixel(43 - 0.5, 124)
            XCTAssertLessThan(edge[0] - edge[1], 10)
            view.mouseDown(with: try mouse(view, .leftMouseDown, 53))
            for _ in 0..<4 { spin() }
            XCTAssertTrue(shown.isHeld)
            XCTAssertGreaterThan(above[0] - (try pixel(53, 98))[0], 10)
            XCTAssertGreaterThan(below[0] - (try pixel(53, 150))[0], 10)
            XCTAssertEqual(try pixel(120, 98), beside)
            XCTAssertEqual(try pixel(53, 124), [255, 0, 0, 255])
            let grown = try pixel(43 - 0.5, 124)
            XCTAssertGreaterThan(grown[0] - grown[1], 60)
            XCTAssertEqual(try pixel(15, 124)[3], 255)
            let layers = shown.layers
            let marker = try XCTUnwrap(layers.firstIndex { $0.cornerRadius > 0 && $0.backgroundColor != nil && shown.frame($0).minY < 100 && shown.frame($0).maxY > 148 })
            let icon = try XCTUnwrap(layers.firstIndex { $0.backgroundColor != nil && shown.frame($0) == CGRect(x: 43, y: 114, width: 20, height: 20) })
            XCTAssertLessThan(marker, icon)
            XCTAssertTrue(layers.allSatisfy { $0.zPosition <= 0 })
            if glass { XCTAssertLessThan(try XCTUnwrap(layers.firstIndex { $0 is LoomGlassLayer }), marker) }
            view.mouseUp(with: try mouse(view, .leftMouseUp, 53))
            for _ in 0..<6 { spin() }
            XCTAssertEqual(try pixel(53, 98), above)
            XCTAssertEqual(try pixel(53, 150), below)
            XCTAssertEqual(try pixel(43 - 0.5, 124), edge)
            view.removeFromSuperview()
        }
    }

    func testARestingBarFollowsAnIconThatChangesAndThenStopsDrawing() throws {
        let view = try elasticTabs(icons: true, selects: true, flips: true)
        for _ in 0..<4 { spin() }
        let root = try XCTUnwrap(view.layer)
        func dark(_ x: Int) throws -> Bool { try barRow(view)[x * 2][0] < 120 }
        for step in 0..<6 {
            let left = step % 2 == 1
            view.runtime.set("flip", .bool(!left))
            view.updateNow()
            for _ in 0..<2 { spin() }
            XCTAssertEqual(try dark(244), left, "step \(step)")
            XCTAssertEqual(try dark(254), !left, "step \(step)")
        }
        for _ in 0..<4 { spin() }
        let redraws = RedrawCounter(root), draws = LoomShaders.drawCount, counters = view.renderPasses
        for _ in 0..<5 {
            spin()
            redraws.sample(root)
        }
        XCTAssertEqual(redraws.count, 0)
        XCTAssertEqual(LoomShaders.drawCount, draws)
        XCTAssertEqual(view.renderPasses, counters)
    }

    func testAPressThatTurnsTheLensOnLiftsItLikeEveryOtherPress() throws {
        var frames: [CGRect] = [], springs: [[Double]?] = []
        for enabled in [true, false] {
            LoomTabGroup.lensEnabled = { enabled }
            let view = try elasticTabs(), tabs = mounted(view)
            LoomTabGroup.lensEnabled = { true }
            view.needsLayout = true
            spin()
            let clock = view.frameClock
            clock.useManualTime(period: 1.0 / 60)
            view.mouseDown(with: try mouse(view, .leftMouseDown, 151))
            springs.append(tabs.spring)
            view.mouseDragged(with: try mouse(view, .leftMouseDragged, 151))
            clock.advanceManual(to: clock.frameTarget + 3)
            view.updateNow()
            XCTAssertTrue(tabs.isHeld)
            frames.append(try XCTUnwrap(tabs.marker))
            view.dropPress()
        }
        let lift = LoomGlassPressSpringParameters.barLiftOn
        XCTAssertEqual(frames[0], frames[1])
        XCTAssertEqual(springs, [[lift.mass, lift.stiffness, lift.damping].map { Double($0) }, [lift.mass, lift.stiffness, lift.damping].map { Double($0) }])
    }

    func testTheHighlightIsNotDrawnTwiceWhenThePressStarts() throws {
        for (from, to) in [(53.0, 53.0), (53.0, 347.0)] {
            let view = try elasticTabs()
            for _ in 0..<3 { spin() }
            func red(_ x: Double) throws -> Int { try barRow(view)[Int(x * 2)][0] }
            let rest = try red(from), bar = try red(200)
            XCTAssertGreaterThan(abs(rest - bar), 10)
            view.mouseDown(with: try mouse(view, .leftMouseDown, CGFloat(to)))
            XCTAssertTrue(mounted(view).isHeld)
            let first = try red(from)
            XCTAssertLessThan(abs(first - bar), abs(rest - bar) + 6)
            view.dropPress()
        }
    }

    func testTheHighlightReturnsAfterATabIsMoved() throws {
        let view = try elasticTabs(reorder: true), tabs = mounted(view)
        func highlight() throws -> CGRect? {
            let row = try barRow(view), bar = row[780][0]
            let marked = row.indices.filter { abs(row[$0][0] - bar) > 10 }
            guard let first = marked.first, let last = marked.last else { return nil }
            return CGRect(x: CGFloat(first) / 2, y: 0, width: CGFloat(last + 1 - first) / 2, height: 1)
        }
        let resting = try XCTUnwrap(highlight())
        view.mouseDown(with: try mouse(view, .leftMouseDown, 249))
        for _ in 0..<4 { spin() }
        for x in [240.0, 210, 200] {
            view.mouseDragged(with: try mouse(view, .leftMouseDragged, CGFloat(x)))
            spin()
        }
        XCTAssertTrue(tabs.isPicked)
        XCTAssertFalse(try highlight().map { $0.intersects(resting) } ?? false)
        view.mouseUp(with: try mouse(view, .leftMouseUp, 249))
        for _ in 0..<8 { spin() }
        let returned = try XCTUnwrap(highlight())
        XCTAssertEqual(returned.minX, resting.minX, accuracy: 0.01)
        XCTAssertEqual(returned.width, resting.width, accuracy: 0.01)
    }

    func testTheBarDrawsItsRestingIconsAndNeverLosesThem() throws {
        for reorder in [false, true] {
            let view = try elasticTabs(icons: true, reorder: reorder)
            for _ in 0..<4 { spin() }
            func checkShown(_ step: String) throws {
                var runs = 0, length = 0
                for pixel in try barRow(view) {
                    let color = Array(pixel.prefix(3))
                    let marked = pixel[3] > 200 && ((color.max() ?? 255) < 150 || color[2] - color[0] > 80)
                    length = marked ? length + 1 : 0
                    if length == 12 { runs += 1 }
                }
                XCTAssertEqual(runs, 4, step)
            }
            func checkRest(_ step: String) throws {
                let row = try barRow(view), shown = mounted(view)
                let icons = shown.layers.filter { $0.backgroundColor != nil && shown.frame($0).size == CGSize(width: 20, height: 20) }
                XCTAssertEqual(icons.count, 12, step)
                XCTAssertEqual(icons.filter { ($0.backgroundColor?.alpha ?? 0) > 0 }.count, 8, step)
                XCTAssertTrue(icons.allSatisfy { $0.mask == nil && !$0.isHidden && $0.opacity == 1 }, step)
                XCTAssertEqual(row[106], [36, 129, 204, 255], step)
                for x in [151, 249, 347] { XCTAssertEqual(row[x * 2], [0, 0, 0, 255], step) }
            }
            try checkRest("rest")
            try checkShown("rest")
            view.mouseDown(with: try mouse(view, .leftMouseDown, 249))
            for step in 0..<12 {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.03))
                try checkShown("press \(step)")
            }
            if reorder {
                for x in [240.0, 210, 200] {
                    view.mouseDragged(with: try mouse(view, .leftMouseDragged, CGFloat(x)))
                    spin()
                    try checkShown("move \(x)")
                }
                view.mouseUp(with: try mouse(view, .leftMouseUp, 249))
            } else {
                view.dropPress()
            }
            for step in 0..<12 {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.03))
                try checkShown("release \(step)")
            }
            for _ in 0..<8 { spin() }
            try checkShown("rest again")
            try checkRest("rest again")
            view.removeFromSuperview()
        }
    }

}

@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomNavigation
@testable import LoomCore
@testable import LoomUI
import XCTest

final class RowReplayTests: OpenStageTestCase {
    private let shelf = """
    state count = 0
    state late = false
    VStack(spacing: 4) {
        Rect().fill("accent").frame(width: 10 + count, height: 12)
        ScrollView {
            VStack(spacing: 6) {
                for i in range(20) key i {
                    HStack(spacing: 6) {
                        PICTURE
                        Rect().fill("red").frame(width: 60, height: 20)
                    }
                    .padding(4).background("surface").cornerRadius(8)
                }
            }
        }
        .fillWidth().grow()
    }
    .fillWidth().fillHeight()
    """

    private func led(_ screen: Screen, _ size: CGSize, _ scale: Double, steps: Int, reuses: Bool, _ act: @escaping (Int) -> Void) throws -> Data {
        var next = 0
        screen.painter.reusesRows = reuses
        let page = try XCTUnwrap(screen.leadPage())
        loom_host_open_window(0, screen.title, Float(size.width), Float(size.height), false, false, page)
        return try captureData(size, scale, step: { _ in
            guard next < steps else { return false }
            act(next)
            next += 1
            return true
        })
    }

    private func shelf(_ picture: String, steps: Int, scrolls: Bool = false, reuses: Bool = true) throws -> (picture: Data, replayed: Int) {
        let folder = try temporaryFolder()
        let leaf = """
        <svg width="24" height="24" viewBox="0 0 24 24"><linearGradient id="g"><stop stop-color="#00aa44"/><stop offset="1" stop-color="#0044aa"/></linearGradient>\
        <path d="M12 2C18 6 22 10 20 20C10 22 4 16 2 6L7 9Z" fill="url(#g)"/><path d="M3 21L21 3" stroke="currentColor" stroke-width="2" stroke-dasharray="4 3"/></svg>
        """
        try Data(leaf.utf8).write(to: folder.appendingPathComponent("leaf.svg"))
        let page = folder.appendingPathComponent("page.loom"), size = CGSize(width: 160, height: 240)
        try Data(shelf.replacingOccurrences(of: "PICTURE", with: picture).utf8).write(to: page)
        let screen = try Screen(Options([page.path, "--icons", folder.path, "--size", "160,240"]))
        var earlier = 0
        let picture = try led(screen, size, 2, steps: steps, reuses: reuses) { step in
            if step == 0 { earlier = screen.replayedRows }
            screen.change(0) { $0.set("count", .int(step)) }
            if scrolls { loom_host_send_scroll(80, 120, 0, step == 5 ? 4 : -7) }
        }
        return (picture, screen.replayedRows - earlier)
    }

    func testRowsWithAnIconAreCopiedLikeRowsWithoutOne() throws {
        let plain = "Rect().frame(width: 24, height: 24)", still = try shelf(plain, steps: 6).replayed, scrolled = try shelf(plain, steps: 6, scrolls: true).replayed
        XCTAssertGreaterThan(still, 0)
        XCTAssertGreaterThan(scrolled, 0)
        let singlePicturesCopyPaths = loom_glass_supported()
        for (icon, copiesAtRest, copiesWhileScrolling) in [("leaf", singlePicturesCopyPaths, false), ("nothing", true, true), ("avatar:Ann Lee", true, true)] {
            let picture = "Image(\"\(icon)\").color(\"accent\").frame(width: 24, height: 24)"
            for scrolls in [false, true] {
                let painted = try shelf(picture, steps: 6, scrolls: scrolls, reuses: false), copied = try shelf(picture, steps: 6, scrolls: scrolls)
                XCTAssertEqual(painted.replayed, 0)
                XCTAssertEqual(copied.replayed, scrolls ? (copiesWhileScrolling ? scrolled : 0) : (copiesAtRest ? still : 0), "\(icon), scrolls: \(scrolls)")
                XCTAssertEqual(copied.picture, painted.picture, "\(icon), scrolls: \(scrolls)")
            }
        }
    }

    private let deep = ".rotation3D(30, axis: \"y\", perspective: 300)"

    func testAnIconTurnedWithDepthIsPaintedInEveryFrame() throws {
        let icon = "Image(\"leaf\").color(\"accent\").frame(width: 24, height: 24)"
        for scrolls in [false, true] {
            let painted = try shelf(icon + deep, steps: 6, scrolls: scrolls, reuses: false), shown = try shelf(icon + deep, steps: 6, scrolls: scrolls)
            XCTAssertEqual(shown.replayed, 0)
            XCTAssertEqual(shown.picture, painted.picture, "scrolls: \(scrolls)")
            XCTAssertNotEqual(shown.picture, try shelf(icon, steps: 6, scrolls: scrolls).picture)
        }
    }

    private func play(of source: String, _ steps: Int, scale: Double = 2, reuses: Bool, _ act: @escaping (Int, Screen) -> Void) throws -> (picture: Data, replays: [Int]) {
        let size = CGSize(width: 260, height: 300)
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: ["rows": .list((0..<40).map(Value.int))])
        var counts: [Int] = []
        let picture = try led(screen, size, scale, steps: steps, reuses: reuses) { step in
            counts.append(screen.replayedRows)
            act(step, screen)
        }
        counts.append(screen.replayedRows)
        return (picture, zip(counts.dropFirst(), counts).map { $0 - $1 })
    }

    private func compare(of source: String, _ steps: some Sequence<Int>, scale: Double = 2, _ act: @escaping (Int, Screen) -> Void) throws {
        for count in steps {
            let painted = try play(of: source, count, scale: scale, reuses: false, act), replayed = try play(of: source, count, scale: scale, reuses: true, act)
            XCTAssertEqual(replayed.picture, painted.picture, "step \(count) at \(scale)x")
        }
    }

    private func scrollAtEdge(_ step: Int, _ screen: Screen, lastDelta: Float) {
        switch step {
        case 4, 5: loom_host_send_scroll(100, 100, 0, -7)
        case 9: screen.change(0) { $0.set("tall", .double(231)) }
        case 13: screen.change(0) { $0.set("tall", .double(190)) }
        case 17: loom_host_send_scroll(100, 100, 0, lastDelta)
        default: break
        }
    }

    func testRowsCutByTheEdgeReplayInTheirPlace() throws {
        let source = """
        state rows = []
        state tall = 205
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 4) {
                    for row in rows key row {
                        HStack(spacing: 6) {
                            Rect().fill(row % 2 == 0 ? "accent" : "red").frame(width: 20, height: 40)
                            if row == 1 { Image("icon.unknown").frame(width: 16, height: 16) }
                            if row % 3 == 0 { ZStack { Rect().fill("green").frame(width: 64, height: 32) }.frame(width: 40, height: 40).cornerRadius(9).clip() }
                            if row == 2 { Circle().fill("green").frame(width: 16, height: 16).offset(x: 100, y: 100) }
                            VStack(alignment: "leading", spacing: 2) { for line in [1, 2, 3] key line { Text("Line \\(line)").font(size: 10) } }
                        }.padding(4).background("surface").cornerRadius(7).shadow(color: "text", radius: 6, opacity: 0.5)
                    }
                }
            }.fillWidth().frame(height: tall)
        }.fillWidth().fillHeight()
        """
        func act(_ step: Int, _ screen: Screen) { self.scrollAtEdge(step, screen, lastDelta: -80.4) }
        for scale in [1.0, 1.25, 1.5, 2] { try compare(of: source, [3, 5, 6, 7, 10, 11, 14, 15] + (scale == scale.rounded() ? [18, 19, 22] : []), scale: scale, act) }
        let replays = try play(of: source, 22, reuses: true, act).replays
        XCTAssertEqual(replays[2], 6)
        XCTAssertLessThan(replays[5], 6)
        XCTAssertEqual(replays[9], 0)
        XCTAssertEqual(replays[12], 6)
        XCTAssertEqual(replays[21], 7)
    }

    private func keptPictures(_ handle: UInt64) -> [LoomKeptPicture] {
        (0..<loom_host_page_kept_picture(handle, 0).count).map { loom_host_page_kept_picture(handle, $0) }
    }

    private func messages(_ part: String, steps: Int, scale: Double = 1, reuses: Bool) throws -> (picture: Data, replayed: Int, kept: Int, resting: Int) {
        let size = CGSize(width: 200, height: 220)
        let document = try LoomCompiler.compile("""
        ScrollView { for n in \(Array(0..<20)) key n {
            ZStack(alignment: .topLeading) { \(part) Text("Row \\(n)").font(size: 12) }.fillWidth().frame(height: 36).hoverColor("highlight")
        } }.fillWidth().fillHeight()
        """)
        let folder = try temporaryFolder(), media = folder.appendingPathComponent("media.json"), devkit = (0..<4).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
        for name in ["sample.png", "sample.gif"] { try FileManager.default.copyItem(at: devkit.appendingPathComponent("media/fixtures/" + name), to: folder.appendingPathComponent(name)) }
        try #"{"still": "sample.png", "moving": "sample.gif"}"#.write(to: media, atomically: true, encoding: .utf8)
        let screen = try Screen(document: document, title: "", size: size, state: [:], images: Images(icons: nil, media: media))
        let picture = try led(screen, size, scale, steps: steps, reuses: reuses) { step in
            if step % 3 != 2 {
                loom_host_send_scroll(60, 60, 0, step % 7 == 6 ? 5.5 : -4)
            }
            if step == 9 { loom_host_send_mouse(0, 80, 90, false, 0) }
        }
        let handle = try XCTUnwrap(screen.hostedPage?.handle)
        let kept = Int(loom_host_page_kept_picture(handle, 0).rows)
        if reuses, part.contains("still") { XCTAssertEqual(Set(keptPictures(handle).map(\.tint)).subtracting([0]).count, 2, "each color of the mask is kept") }
        var counts = try XCTUnwrap(screen.hostedPage?.observe([.string("rowReplay")]))
        return (picture, try XCTUnwrap(counts.count()), kept, try XCTUnwrap(counts.count()))
    }

    private let raised = #"Rect().fill("red").frame(width: 50, height: 20).zIndex(1) Rect().fill("accent").frame(width: 30, height: 30)"#

    func testRowsWithMasksAndRaisedChildrenAreCopiedLikePlainOnes() throws {
        let whole = [raised, #"Rect().fill("red").frame(width: 40, height: 20).mask("")"#]
        let cut = [#"Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).mask("circle")"#,
                   #"Rect().fill("red").border("accent", width: 3).frame(width: 40, height: 20).offset(x: 6).mask("capsule")"#,
                   #"HStack { Rect().fill("red").frame(width: 20, height: 20).mask(image: "still") Rect().fill("red").border("accent", width: 3).frame(width: 20, height: 20).mask(image: "still") }"#,
                   #"HStack { Text("12").font(size: 10) }.frame(width: 40, height: 20).glass(radius: 10, tint: "accent", border: false, shadow: false, look: "baked")"#]
        for scale in [1.0, 2] {
            for steps in [2, 8, 13, 24] {
                let plain = try messages(#"Rect().fill("red").frame(width: 40, height: 20)"#, steps: steps, scale: scale, reuses: true)
                for part in whole + cut {
                    let painted = try messages(part, steps: steps, scale: scale, reuses: false), copied = try messages(part, steps: steps, scale: scale, reuses: true)
                    if whole.contains(part) { XCTAssertEqual(copied.replayed, plain.replayed, "\(part) step \(steps)") }
                    XCTAssertGreaterThan(copied.replayed, 0, "\(part) step \(steps)")
                    XCTAssertEqual(copied.picture, painted.picture, "\(part) step \(steps) at \(scale)x")
                }
            }
        }
    }

    func testARowThatScrolledAwayLetsGoOfASecret() throws {
        let size = CGSize(width: 120, height: 200)
        window = LoomViewWindow(size: size)
        let source = "ScrollView { for n in \(Array(0..<20)) key n { VStack { Text(\"\").secretText(\"code\").frame(width: 80, height: 30) } } }.fillWidth().fillHeight()"
        let view = try LoomView(document: LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        stage = try DesktopStage(window, title: "Secret")
        stage.show()
        let screen = try XCTUnwrap(view.surface as? Screen)
        view.setSecretText("a1234", for: "code")
        var texts: [UInt32] = [], kept: [UInt32]?
        ledSteps([
            {
                var rows = screen.runtime.pageSession?.handle?.observe([.string("mountedRowCount")])
                XCTAssertEqual(rows?.count(), 20)
                let page = screen.hostedPage?.handle ?? 0
                texts = (0..<21).map { loom_text_private_block(page, $0) }.filter { $0 != 0 }
                loom_host_send_scroll(60, 60, 0, -200)
            },
            {},
            { view.setSecretText(nil, for: "code") },
            {},
            {},
            { kept = texts.filter { loom_text_ascent($0) > 0 } },
        ])
        XCTAssertEqual(texts.count, 20)
        XCTAssertEqual(kept, [])
    }
}

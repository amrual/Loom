import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class NativeScaleFollowTests: LoomUITestCase {
    private func makeView(_ source: String) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 400, encoded: true)
        view.structuralAnimation = 0
        view.media = { _, _ in EmptyControl(followsMotion: true) }
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private static let direct = """
    state pinch = 1
    ZStack(alignment: .topLeading) {
        Rect().fill("#3366cc").frame(width: 100, height: 50).id("d1")
        Media("row:1").frame(width: 100, height: 50).id("m1")
    }.fillWidth().fillHeight().scale(pinch).id("page")
    """

    private func frame(of layer: CALayer, in view: LoomMacPageView) throws -> CGRect {
        layer.convert(layer.bounds, to: try XCTUnwrap(view.layer))
    }

    func testScaleLandsOnADirectNative() throws {
        let view = try makeView(Self.direct)
        let native = try XCTUnwrap(natives(view).first)
        XCTAssertTrue(CATransform3DIsIdentity(try XCTUnwrap(native.layer).transform))
        for pinch in [1.04, 0.96] {
            view.runtime.set("pinch", .double(pinch))
            view.updateNow()
            let drawn = try XCTUnwrap(view.attachmentLayer(id: "d1"))
            let drawnFrame = try frame(of: drawn, in: view)
            let nativeFrame = try frame(of: try XCTUnwrap(native.layer), in: view)
            XCTAssertEqual(try XCTUnwrap(native.layer).transform.m11, CGFloat(pinch), accuracy: 0.0001)
            XCTAssertEqual(nativeFrame.minX, drawnFrame.minX, accuracy: 0.01)
            XCTAssertEqual(nativeFrame.minY, drawnFrame.minY, accuracy: 0.01)
            XCTAssertEqual(nativeFrame.width, drawnFrame.width, accuracy: 0.01)
        }
        view.runtime.set("pinch", .double(1))
        view.updateNow()
        XCTAssertTrue(CATransform3DIsIdentity(try XCTUnwrap(native.layer).transform))
    }
}

final class HostedRowMotionTests: VisibleWindowTestCase {
    private var started = 0.0, hidden = false, kept: EmptyControl?, measure: LoomNativeControlMeasure?

    private func box() -> EmptyControl {
        let box = EmptyControl(layerBacked: true, followsOpacity: true, followsMotion: true)
        box.view.layer?.backgroundColor = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
        return box
    }

    private func open(_ content: String) throws -> LoomMacPageView {
        let view = try hostedPage("state on = false\n" + content, configure: { view in
            view.setFrameSize(CGSize(width: 300, height: 400))
            view.mediaMeasure = self.measure
        }) { [unowned self] _, _ in
            hidden ? nil : kept ?? box()
        }
        change(view, "on")
        started = CACurrentMediaTime()
        return view
    }

    private func change(_ view: LoomMacPageView, _ name: String, _ value: Value = .bool(true)) {
        set(view, name, value)
        CATransaction.flush()
    }

    private func at<T>(_ seconds: Double, _ view: LoomMacPageView, _ body: () throws -> T) throws -> T {
        let layer = try XCTUnwrap(view.layer)
        let sample = started + seconds
        if view.display.advance(to: Date().timeIntervalSince1970 + sample - CACurrentMediaTime()) {
            view.needsLayout = true
            view.updateNow()
        }
        (layer.speed, layer.timeOffset) = (0, sample)
        defer { (layer.speed, layer.timeOffset) = (1, 0) }
        CATransaction.flush()
        if layer.presentation() == nil { _ = try coreAnimationImage(of: layer) }
        return try body()
    }

    private func columns(_ view: LoomMacPageView) throws -> (hosted: [Int], drawn: [Int]) {
        let root = try XCTUnwrap(view.layer?.presentation() ?? view.layer)
        let pixels = try picture(of: root, view.bounds, scale: 1)
        let green = { (x: Int) in (0..<400).map { Int(pixels[$0 * 1200 + x * 4 + 1]) } }
        return (green(50), green(250))
    }

    private let row = ##"HStack(spacing: 0) { Media("m").frame(width: 100, height: 50); Spacer(); Rect().frame(width: 100, height: 50).fill("#ff0000") }.fillWidth()"##

    private func check(_ view: LoomMacPageView, _ name: String, limit: Int = 1) throws {
        let (hosted, drawn) = try columns(view)
        let differing = zip(hosted, drawn).filter { abs($0 - $1) > 8 }
        XCTAssertLessThanOrEqual(differing.count, limit, "\(name): hosted \(Set(hosted).sorted().prefix(4)), drawn \(Set(drawn).sorted().prefix(4))")
    }

    func testAHostedViewTakesTheOpacityOfItsScrollView() throws {
        for (name, content) in [("lazy", lazy(row)), ("scroll", "ScrollView { List(spacing: 0) { \(row) } }"), ("stack", "VStack(spacing: 0) { \(row); Spacer() }")] {
            for opacity in ["0.4", "on ? 0.4 : 1"] {
                let view = try open(content + ".opacity(\(opacity))")
                RunLoop.main.run(until: Date().addingTimeInterval(0.05))
                XCTAssertEqual(try columns(view).drawn.min() ?? 0, 153, accuracy: 2, name)
                try check(view, "\(name) \(opacity)")
            }
        }
    }

    private struct Box { let frame: CGRect, opacity: Float }

    private func boxes(_ view: LoomMacPageView) throws -> [Box] {
        let top = try XCTUnwrap(view.layer?.presentation())
        var found: [Box] = []
        func visit(_ layer: CALayer, _ level: Float) {
            let opacity = level * layer.opacity
            if [CGSize(width: 60, height: 30), CGSize(width: 30, height: 15)].contains(layer.bounds.size), layer.backgroundColor?.components == [1, 0, 0, 1] { found.append(Box(frame: layer.convert(layer.bounds, to: top), opacity: opacity)) }
            layer.sublayers?.forEach { visit($0, opacity) }
        }
        visit(top, 1)
        return found.sorted { ($0.frame.minY, $0.frame.minX) < ($1.frame.minY, $1.frame.minX) }
    }

    private func wait(_ seconds: Double) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

    private func motion(_ keyframes: String, _ rest: String = #"duration: 30, curve: "linear""#) -> String { ".keyframes(\(keyframes), \(rest))" }

    private func pair(own: String = "", row: String = "", when: String = "true") -> String {
        func cell(_ box: String, _ when: String = "true") -> String {
            "ZStack(alignment: .topLeading) { if \(when) { \(box).frame(width: 60, height: 30)\(own).margin(leading: 30, top: 10) } }.frame(width: 150, height: 60)\(row)"
        }
        return ##"HStack(spacing: 0) { \##(cell(##"Media("m")"##, when)); \##(cell(##"Rect().fill("#ff0000")"##)) }.fillWidth()"##
    }

    private func lazy(_ row: String, rows: String = "range(3)") -> String { "ScrollView { List(spacing: 0) { for i in \(rows) key i { \(row) } } }" }

    @discardableResult
    private func compare(_ view: LoomMacPageView, at seconds: Double, _ text: String, count: Int? = nil) throws -> [Box] {
        let found = try at(seconds, view) { try boxes(view) }.filter { $0.frame.minY > -30 && $0.frame.minY < 400 }, hosted = found.filter { $0.frame.midX < 150 }, drawn = found.filter { $0.frame.midX > 150 }
        if let count { XCTAssertEqual(hosted.count, count, text) }
        XCTAssertFalse(drawn.isEmpty, text)
        XCTAssertEqual(hosted.count, drawn.count, text)
        for (hosted, drawn) in zip(hosted, drawn) {
            XCTAssertEqual(hosted.frame.minX, drawn.frame.minX - 150, accuracy: 0.5, text)
            XCTAssertEqual(hosted.frame.minY, drawn.frame.minY, accuracy: 0.5, text)
            XCTAssertEqual(hosted.frame.width, drawn.frame.width, accuracy: 0.5, text)
            XCTAssertEqual(hosted.frame.height, drawn.frame.height, accuracy: 0.5, text)
            XCTAssertEqual(hosted.opacity, drawn.opacity, accuracy: 0.01, text)
        }
        return drawn
    }

    private func begins(_ view: LoomMacPageView) -> [[Double]] {
        natives(view).map { control in
            let layer = control.layer
            return (layer?.animationKeys() ?? []).compactMap { layer?.animation(forKey: $0)?.beginTime }.sorted()
        }.sorted { $0.lexicographicallyPrecedes($1) }
    }

    private func checkMotion(_ row: String, outer: String = "", _ name: String) throws {
        for (place, content) in places(row) {
            let view = try open(content + outer), text = "\(place) \(name)"
            var seen: [Box] = [], handed: [[[Double]]] = []
            for (frame, seconds) in [1.0, 12, 24, 40].enumerated() {
                let first = try compare(view, at: seconds, "\(text) \(frame)", count: place == "lazy" ? 3 : 1).first
                if frame < 3 { handed.append(begins(view)); view.updateNow() }
                if let first, seen.last.map({ $0.frame != first.frame || $0.opacity != first.opacity }) != false { seen.append(first) }
            }
            XCTAssertGreaterThanOrEqual(seen.count, 3, text)
            XCTAssertFalse(handed[0].contains(where: \.isEmpty), text)
            XCTAssertEqual(handed[1], handed[0], text)
            XCTAssertEqual(handed[2], handed[0], text)
        }
    }

    func testAHostedViewShowsTheSamePixelsAsDrawnContentInAMovingRow() throws {
        let moving = row + motion("opacity: on ? [0, 1] : []", #"duration: 60, curve: "linear""#) + motion("y: on ? [40, 20, 20, 0] : []", #"times: [0, 0.3, 0.7, 1], duration: 60, curve: "linear""#)
        for (name, content) in [("lazy", lazy(moving)), ("scroll", "ScrollView { List(spacing: 0) { \(moving) } }"), ("stack", "VStack(spacing: 0) { \(moving); Spacer() }")] {
            let view = try open(content)
            for (seconds, limit) in [(8.55, name == "lazy" ? 4 : 2), (30, 0), (51.45, name == "lazy" ? 4 : 2)] {
                try at(seconds, view) { try check(view, "\(name) \(seconds)", limit: limit) }
            }
        }
    }

    func testHostedAndDrawnKeyframesStayTogether() throws {
        let fade = motion("opacity: on ? [0.2, 1] : []")
        let slide = motion("y: on ? [60, 0] : []")
        let turn = motion("rotation: on ? [40, 0] : []")
        for row in [
            fade, turn,
            motion("x: on ? [40, 0] : [], y: on ? [30, 0] : []"),
            motion("scale: on ? [0.4, 1] : []"),
            motion("scaleX: on ? [0.4, 1] : []"),
            motion("opacity: on ? [0.2, 1] : [], x: on ? [20, 0] : [], scale: on ? [0.5, 1] : []"),
            motion("opacity: on ? [0.2, 1] : [], x: on ? [40, 0] : []", #"duration: 20, delay: 5, curve: "linear""#)
        ] {
            try checkMotion(pair(row: row), row)
        }
        try checkMotion(pair(own: motion("opacity: on ? [0.2, 1] : [], y: on ? [30, 0] : [], scale: on ? [0.5, 1] : []")), "own")
        try checkMotion(pair(row: fade), outer: ".opacity(0.5)", "still")
        try checkMotion(pair(), outer: slide, "scroll view")
        try checkMotion(pair(row: fade), outer: slide, "both")
        try checkMotion(pair(own: motion("scale: on ? [0.5, 1] : []"), row: turn), "nested")
    }

    func testAHostedViewRepeatsItsOwnKeyframesButNotThoseOfItsRow() throws {
        let rest = "duration: 30, repeat: 1000, autoreverse: true"
        for keys in ["opacity: [1, 0.2]", "scale: [1, 0.5]"] {
            for (name, place) in [("lazy", { self.lazy($0) }), ("stack", { "VStack(spacing: 0) { \($0); Spacer() }" })] as [(String, (String) -> String)] {
                let own = try open(place(pair(own: motion(keys, rest)))), row = try open(place(pair(row: motion(keys, rest))))
                for seconds in [1.0, 10, 29, 40, 55, 70] {
                    try compare(own, at: seconds, "\(name) \(keys) \(seconds)", count: name == "lazy" ? 3 : 1)
                    for box in try at(seconds, row, { try boxes(row) }) where box.frame.midX < 150 {
                        XCTAssertEqual(box.opacity, 1, name)
                        XCTAssertEqual(box.frame.width, 60, accuracy: 0.01, name)
                    }
                }
            }
        }
    }

    private func scroll(_ view: LoomMacPageView, to offset: CGFloat) throws {
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: offset, animated: false)
        view.updateNow()
    }

    func testAMovingHostedRowStaysWithDrawnContentWhileTheListScrolls() throws {
        for keys in ["opacity: on ? [0.7, 1] : [], x: on ? [15, 0] : []", "scale: on ? [0.7, 1] : []", "rotation: on ? [20, 0] : []"] {
            let view = try open(lazy(pair(row: motion(keys)), rows: "range(200)"))
            var rows = Set<Int>()
            for step in 0..<12 {
                try scroll(view, to: CGFloat(step) * 37)
                for box in try compare(view, at: Double(step) * 2.4, "\(keys) \(step)") { rows.insert(Int(box.frame.midY + CGFloat(step) * 37) / 60) }
            }
            XCTAssertGreaterThan(rows.count, 8)
            let moving = view.slots.mounts.values.filter { !$0.tracks.isEmpty }.count
            XCTAssertTrue((1..<20).contains(moving), "\(moving)")
            try compare(view, at: 40, "\(keys) settled")
        }
    }

    private let falling = "opacity: on ? [0.2, 1] : [], y: on ? [90, 0] : []"

    func testAHostedRowCreatedInTheMiddleOfAnAnimationJoinsIt() throws {
        let view = try open("state count = 2\n" + lazy(pair(row: motion(falling)), rows: "range(count)"))
        try compare(view, at: 1, "before", count: 2)
        wait(1)
        change(view, "count", .int(4))
        for seconds in [2.0, 10, 20, 40] { try compare(view, at: seconds, "created \(seconds)", count: 4) }
    }

    func testARowKeepsMovingWhenAControlJoinsOrFinishesItsOwnAnimation() throws {
        for mode in ["join", "manual", "finish"] {
            let finishing = mode == "finish"
            let row = pair(own: finishing ? motion("scale: on ? [0.5, 1] : []", "duration: 0.2") : "", row: motion(falling), when: finishing ? "true" : "extra")
            for (name, content) in places(row) {
                let view = try open("state extra = false\n" + content + (finishing ? ".opacity(extra ? 0.9 : 1)" : ""))
                if mode == "manual" {
                    view.frameClock.useManualTime(period: 1.0 / 60)
                    view.frameClock.advanceManual(to: CACurrentMediaTime() + 1000)
                    change(view, "on", .bool(false))
                    change(view, "on")
                    started = CACurrentMediaTime()
                }
                wait(1)
                change(view, "extra")
                for seconds in [2.0, 10, 20, 40] {
                    try compare(view, at: seconds, "\(mode) \(name) \(seconds)", count: name == "lazy" ? 3 : 1)
                }
            }
        }
    }

    func testAHostedViewMadeLateJoinsItsMovingRow() throws {
        hidden = true
        let view = try open(lazy(pair(row: motion(falling))))
        XCTAssertEqual(natives(view).count, 0)
        wait(1)
        hidden = false
        view.updateNow()
        XCTAssertEqual(natives(view).count, 3)
        for seconds in [2.0, 10, 20] { try compare(view, at: seconds, "late \(seconds)", count: 3) }
    }

    func testAListPutBackGoesOnWithItsKeyframes() throws {
        let since = Date().timeIntervalSince1970
        let view = try open("state shown = true\n" + "ZStack { if shown { " + lazy(pair(own: motion("scale: [0.3, 1]", "duration: 30, since: \(since)")), rows: "range(1)") + " } }")
        try compare(view, at: 1, "before", count: 1)
        kept = try XCTUnwrap(view.slots.elements.first?.renderObject as? EmptyControl)
        change(view, "shown", .bool(false))
        XCTAssertEqual(natives(view).count, 0)
        change(view, "shown")
        XCTAssertTrue(view.slots.elements.first?.renderObject === kept)
        for seconds in [1.0, 10, 20] { try compare(view, at: seconds, "back \(seconds)", count: 1) }
    }

    func testAReloadDropsTheKeyframesOfTheOldDocument() throws {
        func page(_ own: String) -> String { "VStack(spacing: 0) { \(pair(own: own)); " + lazy("Text(\"row\")") + " }" }
        for (name, next) in [("other", motion("x: [40, 0]")), ("none", "")] {
            kept = nil
            let view = try open(page(motion("scale: [1, 0.2]", "duration: 30, repeat: 1000, autoreverse: true")))
            try compare(view, at: 10, name, count: 1)
            kept = try XCTUnwrap(view.slots.elements.first?.renderObject as? EmptyControl)
            let document = try Document(data: LoomCompiler.compile("state on = false\n" + page(next)).encoded())
            view.reload(context: LoomUIContext(theme: .dark, localize: { $0 }), document: document)
            CATransaction.flush()
            started = CACurrentMediaTime()
            XCTAssertTrue(view.slots.elements.first?.renderObject === kept, name)
            for seconds in [1.0, 10, 20] { try compare(view, at: seconds, "\(name) \(seconds)", count: 1) }
        }
    }

    private func places(_ row: String) -> [(name: String, content: String)] { [("lazy", lazy(row)), ("stack", "VStack(spacing: 0) { \(row); Spacer() }")] }

    private func play(_ view: LoomMacPageView, _ seconds: Double) {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end { wait(0.02); view.updateNow() }
        CATransaction.flush()
    }

    @discardableResult private func checkPhase(_ text: String, line: UInt = #line, setUp: () throws -> LoomMacPageView) throws -> LoomMacPageView {
        var view = try setUp(), gaps = [try phaseGap(view, text, line: line)]
        while gaps[gaps.count - 1] >= 0.012, gaps.count < 3 {
            view = try setUp()
            gaps.append(try phaseGap(view, text, line: line))
        }
        XCTAssertLessThan(gaps[gaps.count - 1], 0.012, "\(text) \(gaps)", line: line)
        return view
    }

    private func phaseGap(_ view: LoomMacPageView, _ text: String, line: UInt) throws -> Double {
        var drawn: [CAAnimation] = [], hosted: [CAAnimation] = []
        func visit(_ layer: CALayer) {
            for key in layer.animationKeys() ?? [] {
                guard let animation = layer.animation(forKey: key) else { continue }
                if key.contains("slot.") { hosted.append(animation) } else if animation is CAKeyframeAnimation { drawn.append(animation) }
            }
            layer.sublayers?.forEach(visit)
        }
        visit(try XCTUnwrap(view.layer))
        XCTAssertFalse(hosted.isEmpty, text, line: line)
        return try hosted.map { animation in
            try XCTUnwrap(drawn.filter { $0.duration == animation.duration }.map { abs($0.beginTime - animation.beginTime) }.min(), text, line: line)
        }.max() ?? .infinity
    }

    private func compareNow(_ view: LoomMacPageView, _ text: String, after seconds: [Double] = [0.1, 0.35, 0.6, 0.85]) throws {
        started = CACurrentMediaTime()
        for seconds in seconds { try compare(view, at: seconds, "\(text) \(seconds)") }
    }

    func testAHostedViewKeepsThePhaseOfItsDrawnTwin() throws {
        for keys in ["scale: on ? [1, 0.5] : []", "opacity: on ? [1, 0.2] : []"] {
            for (name, content) in places(pair(own: motion(keys, #"duration: 2, repeat: true, curve: "linear""#))) {
                try checkPhase("\(name) \(keys)") {
                    let view = try open(content)
                    play(view, 0.7)
                    return view
                }
            }
        }
        for (name, content) in places(pair(own: motion("x: on ? (other ? [60, 0] : [0, 60]) : []", #"duration: 3, settle: 0.3, curve: "linear""#))) {
            try checkPhase("\(name) settle") {
                let view = try open("state other = false\n" + content)
                play(view, 0.2)
                change(view, "other")
                play(view, 0.6)
                return view
            }
        }
    }

    func testAnEndlessHostedViewGoesOnWhenTheFadeOfItsRowEnds() throws {
        let endless = #"duration: 6, repeat: true, curve: "linear""#, long = #"duration: 1, repeat: 1000, autoreverse: true, curve: "linear""#
        for (own, fade) in [(motion("rotation: on ? [0, 360] : []", endless), 0.3), (motion("scale: on ? [1, 0.4] : []", endless), 0.6), (motion("scale: on ? [1, 0.4] : []", long), 0.3)] {
            let view = try checkPhase(own) {
                let view = try open(lazy(pair(own: own, row: motion("opacity: on ? [0, 1] : []", "duration: \(fade)"))))
                play(view, fade + 0.6)
                return view
            }
            try compareNow(view, own)
        }
        let view = try open(lazy(pair(own: motion("scale: on ? [1, 0.4] : []", long), row: motion("opacity: on ? [0.2, 1] : []", #"duration: 30, curve: "linear""#))))
        try compare(view, at: 0.8, "together")
        try compare(view, at: 1.4, "together")
    }

    func testAMovingHostedViewKeepsItsPhaseWhenItsRowStartsToFade() throws {
        for rest in [#"duration: 6, repeat: true, curve: "linear""#, #"duration: 30, curve: "linear""#] {
            let view = try checkPhase(rest) {
                let view = try open("state other = false\n" + lazy(pair(own: motion("scale: on ? [1, 0.4] : []", rest), row: motion("opacity: other ? [0.2, 1] : []", "duration: 5")), rows: "range(6)"))
                play(view, 0.7)
                return view
            }
            let alone = try XCTUnwrap(begins(view).first?.first)
            change(view, "other")
            XCTAssertEqual(begins(view).map(\.count), Array(repeating: 2, count: 6), rest)
            for begin in begins(view).joined() { XCTAssertEqual(begin, alone, accuracy: 0.0001, rest) }
            try compareNow(view, rest)
        }
    }

    func testAMovingHostedViewFollowsTheAnimationAroundIt() throws {
        for (own, around) in [("opacity: [1, 0.2]", "opacity(on ? 1 : 0)"), ("opacity: [1, 0.2]", "offset(x: on ? 40 : 0)"), ("scale: [1, 0.5]", "offset(x: on ? 40 : 0)"), ("scale: [1, 0.5]", "scale(on ? 1 : 0.5)"), ("scale: [1, 0.5]", "opacity(on ? 1 : 0)")] {
            for (name, content) in places(pair(own: motion(own, #"duration: 4, repeat: 1000, autoreverse: true, curve: "linear""#), row: ".\(around).animation(duration: 0.6, curve: \"linear\")")) {
                let view = try open(content), text = "\(name) \(own) \(around)"
                wait(1)
                started = CACurrentMediaTime()
                for seconds in [0, 1.9, 5] { try compare(view, at: seconds, "\(text) \(seconds)", count: name == "lazy" ? 3 : 1) }
            }
        }
    }

    func testAHostedViewKeepsItsPivotWhileItsListIsPulledPastItsEnd() throws {
        for own in [motion("scale: [1, 0.4]"), motion("scale: [0.4, 0.4], x: [0, 9]")] {
            let view = try open("ScrollView { VStack(spacing: 0) { \(pair(own: own)); Media(\"other\").frame(width: 9, height: 9).id(\"other\"); Rect().frame(width: 9, height: 900) } }")
            let scroll = try XCTUnwrap(view.tree)
            XCTAssertEqual(scroll.kind, .scroll)
            func pull(_ distance: CGFloat, _ text: String) throws {
                view.scrollElasticity = .automatic
                view.scroll(scroll, by: -distance - scroll.scrollOffset.y)
                view.updateNow()
                CATransaction.flush()
                XCTAssertEqual(try compare(view, at: 20, "\(own) \(text)", count: 1).first?.frame.midY ?? 0, 25 + distance, accuracy: 0.5, text)
            }
            try pull(0, "rest")
            try pull(80, "pulled")
            view.releaseNative(id: "other")?.removeFromSuperview()
            try pull(80, "released")
            try pull(0, "back")
        }
    }

    func testAHostedViewPutInTheMiddleOfAnAnimationJoinsIt() throws {
        for (name, content) in places(pair(row: motion(falling)).replacingOccurrences(of: "Media(\"m\")", with: "Media(\"m\").id(\"m\")")) {
            let view = try open(content.replacingOccurrences(of: "range(3)", with: "range(1)"))
            wait(0.5)
            let first = try XCTUnwrap(view.releaseNative(id: "m"), name)
            first.removeFromSuperview()
            XCTAssertEqual(first.layer?.animationKeys() ?? [], [], name)
            for text in ["back", "swapped"] {
                view.media = { [unowned self] _, _ in box() }
                view.updateNow()
                CATransaction.flush()
                for seconds in [1.0, 10, 20] { try compare(view, at: seconds, "\(name) \(text) \(seconds)", count: 1) }
            }
        }
    }

    func testAHostedViewFollowsARowThatGrowsWithoutAStateChange() throws {
        var height: CGFloat = 40
        let cell = { (box: String) in "VStack(spacing: 0) { \(box).frame(width: 60, height: 30); Media(\"tall\") }.frame(width: 150)" + self.motion("scale: on ? [0.5, 1] : []") }
        measure = { element, _ in element.image == "tall" ? CGSize(width: 40, height: height) : nil }
        let view = try open(lazy(##"HStack(spacing: 0) { \##(cell(##"Media("m")"##)); \##(cell(##"Rect().fill("#ff0000")"##)) }.fillWidth()"##, rows: "range(1)"))
        try compare(view, at: 1, "low", count: 1)
        height = 140
        view.invalidateMedia { $0 == "tall" }
        view.updateNow(); CATransaction.flush()
        try compare(view, at: 2, "high", count: 1)
        try compare(view, at: 20, "high", count: 1)
    }

    func testAHostedViewMadeLateAfterAScrollKeepsThePivotOfItsRow() throws {
        hidden = true
        let view = try open(lazy(pair(row: motion("scale: on ? [0.5, 1] : []")), rows: "range(10)"))
        try scroll(view, to: 100)
        hidden = false
        view.updateNow(); CATransaction.flush()
        for seconds in [2.0, 10, 20] { try compare(view, at: seconds, "late \(seconds)") }
    }

    func testAHostedViewGoesOnWhenThePagePlacesItAnotherWay() throws {
        let view = try open(lazy(pair(row: motion(falling)))), child = try LoomCompiler.compile("Text(\"child\")")
        try compare(view, at: 1, "rows")
        for seconds in [2.0, 6] {
            view.childDocuments = view.childDocuments.isEmpty ? ["child": LoomChildDocument(document: child)] : [:]
            view.updateNow(); CATransaction.flush()
            XCTAssertEqual(view.childDocuments.isEmpty, seconds == 6)
            XCTAssertFalse(view.slots.mounts.isEmpty)
            for later in [0.0, 1, 3] { try compare(view, at: seconds + later, "\(seconds) \(later)") }
        }
    }

    func testAHostedViewMovesFromAStillOffsetOrScale() throws {
        for still in [".offset(x: 12, y: 8)", ".scale(0.5)", ".offset(x: 12).scale(0.5)"] {
            for place in ["own", "row"] {
                let keys = motion("x: on ? [40, 0] : [], y: on ? [30, 0] : [], opacity: on ? [0.2, 1] : []")
                let content = lazy(place == "own" ? pair(own: still, row: keys) : pair(row: keys + ".frame(width: 150, height: 60)" + still))
                let view = try open(content)
                for seconds in [1.0, 12, 24, 40] { try compare(view, at: seconds, "\(still) \(place) \(seconds)", count: 3) }
            }
        }
    }

    func testAMovingRowWithoutAControlHandsNothingOver() throws {
        let view = try open(lazy(pair(row: motion(falling)).replacingOccurrences(of: #"Media("m")"#, with: #"Media("layer:m")"#)))
        XCTAssertEqual(view.slots.mounts.values.filter { !$0.tracks.isEmpty }.count, 0)
    }

    func testAHostedViewStopsWhenItsRowStopsOrLeavesEarly() throws {
        let view = try open("state count = 3\n" + lazy(pair(row: motion("opacity: on ? [0.2, 1] : [], x: on ? [40, 0] : []")), rows: "range(count)"))
        change(view, "count", .int(1))
        try compare(view, at: 5, "removed", count: 1)
        XCTAssertEqual(natives(view).count, 1)
        change(view, "on", .bool(false))
        let still = try XCTUnwrap(compare(view, at: 5, "stopped", count: 1).first)
        XCTAssertEqual(still.opacity, 1)
        XCTAssertEqual(still.frame.minX, 180, accuracy: 0.01)
        XCTAssertEqual(begins(view), [[]])
    }

    func testAListWithoutMovingRowsHasNoTracks() throws {
        for extra in ["", ".keyframes(opacity: on ? [0.5, 1] : [], duration: 9)"] {
            let view = try open("ZStack { " + lazy(pair(), rows: "range(500)") + "; Rect().frame(width: 9, height: 9)\(extra) }")
            for step in 0..<10 {
                try scroll(view, to: CGFloat(step) * 90)
                view.updateNow()
                XCTAssertEqual(view.slots.mounts.values.filter { !$0.tracks.isEmpty }.count, 0)
                XCTAssertEqual(Set(begins(view)), [[]])
                XCTAssertLessThan(natives(view).count, 40)
            }
            try compare(view, at: 0, "scrolled")
        }
    }
}

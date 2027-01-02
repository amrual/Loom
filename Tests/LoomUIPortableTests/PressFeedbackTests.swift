import Foundation
import LoomCompiler
import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class PressFeedbackTests: XCTestCase {
    private var runtimes: [LoomTestPage] = []

    override func tearDown() { runtimes = [] }

    private func views(_ source: String) throws -> [String: Element] {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(source))
        runtimes.append(runtime)
        var views: [String: Element] = [:]
        runtime.root.forEachDescendant { e in
            guard !e.style.id.isEmpty else { return }
            views[e.style.id] = e
        }
        return views
    }

    private func view(_ modifiers: String = "") throws -> Element {
        let views = try views("ZStack { Rect()\(modifiers).id(\"view\") }")
        return try XCTUnwrap(views["view"])
    }

    func testControlsThatShowAPressThemselvesDoNotAnswerIt() throws {
        let views = try views("""
        state on = false
        state level = 0.5
        state tab = 0
        state days = [1704067200.0, 1704153600.0]
        state series = [["id": "a", "name": "A", "values": [1.0, 5.0]]]
        state range = [0.0, 1.0]
        state visible = ["a"]
        VStack {
            Toggle(on).id("toggle")
            Slider(level).id("slider")
            StepSlider(value: level, steps: ["a", "b"]).id("step slider")
            Segments(titles: ["A", "B"], binding: $tab).id("segments")
            Chart(type: .line, series: series, x: days, range: $range, visible: $visible).id("chart")
            ChartPreview(type: .line, series: series, x: days, range: $range, visible: $visible).id("preview")
            ChartLegend(series: series, visible: $visible).id("legend")
            Button("Send") {}.id("button")
            Rect().onTap {}.id("rect")
        }
        """)
        XCTAssertEqual(views.filter { LoomPressFeedback.applies(to: $0.value) }.keys.sorted(), ["button", "rect"])
    }

    func testScalingThatIsSwitchedOffStillReleases() throws {
        let scaled = try view(".pressScale(0.9)"), plain = try view()
        for pressed in [true, false] {
            XCTAssertEqual(LoomPressFeedback.scaling(of: plain, pressed: pressed, allowed: false), .none)
            XCTAssertEqual(LoomPressFeedback.scaling(of: scaled, pressed: pressed, allowed: true), .animated)
            XCTAssertEqual(LoomPressFeedback.scaling(of: scaled, pressed: pressed, allowed: false), pressed ? .switchedOff : .animated)
        }
    }

    func testAScaleStartsOnlyOnAChange() throws {
        let press = try XCTUnwrap(LoomPressScale(0.9, pressed: true, isDown: false))
        XCTAssertEqual([press.from, press.to], [1, 0.9])
        let release = try XCTUnwrap(LoomPressScale(0.9, pressed: false, isDown: true))
        XCTAssertEqual([release.from, release.to], [0.9, 1])
        XCTAssertNil(LoomPressScale(0.9, pressed: true, isDown: true))
        XCTAssertNil(LoomPressScale(0.9, pressed: false, isDown: false))
    }

    func testAPressCanGoOnFromTheScaleItFindsAndCanBeStill() throws {
        func ends(_ pressed: Bool, current: CGFloat?, still: Bool) throws -> [CGFloat] {
            let change = try XCTUnwrap(LoomPressScale(0.9, pressed: pressed, isDown: !pressed, current: current, still: still))
            return [change.from, change.to]
        }
        XCTAssertEqual(try ends(true, current: 0.95, still: false), [0.95, 0.9])
        XCTAssertEqual(try ends(true, current: nil, still: false), [1, 0.9])
        XCTAssertEqual(try ends(false, current: 0.95, still: false), [0.9, 1])
        XCTAssertEqual(try ends(true, current: 0.95, still: true), [0.9, 0.9])
        XCTAssertEqual(try ends(false, current: 0.95, still: true), [1, 1])
    }

    func testTheGlassPressUsesTheSameSpring() {
        let spring = GlassPressDispatchPolicy.spring
        XCTAssertEqual([spring.mass, spring.stiffness, spring.damping], [5, 900, 88])
        XCTAssertEqual(GlassPressDispatchPolicy.duration, LoomPressFeedback.springDuration)
    }

    func testTheHostScalesAroundTheWholePixelNearItsCentre() throws {
        let press = try XCTUnwrap(LoomPressScale(1.5, pressed: true, isDown: false)), size = CGSize(width: 31, height: 28)
        let cases: [(anchor: CGPoint, scale: CGFloat, still: CGPoint)] = [
            (.zero, 1, CGPoint(x: 15, y: 14)), (CGPoint(x: 0.5, y: 0.5), 1, CGPoint(x: -0.5, y: 0)),
            (CGPoint(x: 1, y: 0), 1, CGPoint(x: -16, y: 14)), (.zero, 2, CGPoint(x: 15.5, y: 14))
        ]
        for (anchor, scale, still) in cases {
            let transforms = press.transforms(size: size, anchor: anchor, backingScale: scale)
            XCTAssertEqual(transforms.from, .identity)
            XCTAssertEqual(transforms.to, LoomTransform3D(affine: LoomTransform(a: 1.5, b: 0, c: 0, d: 1.5, tx: -still.x / 2, ty: -still.y / 2)))
        }
        let release = try XCTUnwrap(LoomPressScale(1.5, pressed: false, isDown: true)).transforms(size: size, anchor: .zero, backingScale: 1)
        XCTAssertEqual(release.from, press.transforms(size: size, anchor: .zero, backingScale: 1).to)
        XCTAssertEqual(release.to, .identity)
    }
}

import CLoomMacDisplay
import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TextAlongPathTests: XCTestCase {
    override func tearDown() {
        TextLayer.reducesMotion = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
        super.tearDown()
    }

    func render(_ source: String) throws -> (LoomMacPageView, NSWindow, CALayer) {
        let view = try openPage(source, width: 400, height: 400, images: FakeImageSource(), encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window, try XCTUnwrap(view.attachmentLayers(id: "ring").first))
    }


    func testClustersSitOnThePathAtTheirShapedAdvances() throws {
        TextLayer.reducesMotion = { true }
        let (view, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("office · WiW ffi").font(size: 15).id("ring").alongPath(rect: [10, 10, 284, 316], radius: 34, offset: 40)
        }
        """)
        let letters = try XCTUnwrap((LoomMacKeptPaint(layer) as? TextPathLetters))
        let element = try XCTUnwrap(view.element(id: "ring"))
        let box = view.text.box(element, maxWidth: element.frame.width)
        let pens = TextPathLetters.pens(box)
        XCTAssertGreaterThan(letters.clusters.count, 8)
        let distances = letters.clusters.map(\.distance)
        XCTAssertEqual(distances, distances.sorted())
        let expected = pens.values.map { $0.x + $0.advance / 2 }.sorted()
        for d in distances { XCTAssertTrue(expected.contains { abs($0 - d) < 0.001 }) }
        for c in letters.clusters {
            XCTAssertEqual(c.layer.position.x, 84 + c.distance, accuracy: 0.001)
            XCTAssertEqual(c.layer.position.y, 10, accuracy: 0.001)
            XCTAssertEqual(atan2(c.layer.transform.m12, c.layer.transform.m11), 0, accuracy: 0.001)
            XCTAssertNil(c.layer.animation(forKey: TextPathLetters.animationKey))
        }
        XCTAssertNil(layer.contents)
        _ = window
    }

    func testArabicKeepsShapedAdvances() throws {
        TextLayer.reducesMotion = { true }
        let (_, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("مرحبا بالعالم").font(size: 15).id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34)
        }
        """)
        let letters = try XCTUnwrap((LoomMacKeptPaint(layer) as? TextPathLetters))
        let gaps = zip(letters.clusters.map(\.distance).sorted().dropFirst(), letters.clusters.map(\.distance).sorted()).map { $0 - $1 }
        XCTAssertGreaterThan(letters.clusters.count, 8)
        XCTAssertGreaterThan((gaps.max() ?? 0) - (gaps.min() ?? 0), 1)
        _ = window
    }

    func testSpeedRunsOnTheRenderServerFromEachClustersDistance() throws {
        TextLayer.reducesMotion = { false }
        let (_, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("UQAR EBVW").font(size: 13).id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34, speed: 18)
        }
        """)
        let letters = try XCTUnwrap((LoomMacKeptPaint(layer) as? TextPathLetters))
        for c in letters.clusters {
            let move = try XCTUnwrap(c.layer.animation(forKey: TextPathLetters.animationKey) as? CAKeyframeAnimation)
            XCTAssertEqual(move.duration, CFTimeInterval((928 + 68 * Double.pi) / 18), accuracy: 0.0001)
            XCTAssertEqual(move.timeOffset, CFTimeInterval(c.distance / 18), accuracy: 0.0001)
            XCTAssertEqual(move.repeatCount, .infinity)
            XCTAssertNotNil(c.layer.animation(forKey: TextPathLetters.animationKey + ".rotation"))
        }
        _ = window
    }

    func testTextWithoutAlongPathMakesNoPathLayers() throws {
        let view = try openPage("ZStack { Text(\"plain\").id(\"ring\") }", width: 400, height: 400, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        let finder = LoomPageFinder(projection: LoomTextFindProjection())
        let result = expectation(description: "plain text")
        finder.onResult = { if $0["status"] == "complete" { XCTAssertEqual($0["count"], 1); result.fulfill() } }
        finder.find("plain", in: view)
        wait(for: [result], timeout: 2)
        XCTAssertTrue(view.attachmentLayers(id: "ring").allSatisfy { !(LoomMacKeptPaint($0) is TextPathLetters) })
        _ = window
    }

    func testCentreAnchorRepeatAndTrackingPlaceCopiesAroundTheRing() throws {
        TextLayer.reducesMotion = { true }
        let (view, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("UQAR EBVW").font(size: 13).monospaced().id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34, offset: 108, anchor: "center", repeat: 2, tracking: 3)
        }
        """)
        let letters = try XCTUnwrap((LoomMacKeptPaint(layer) as? TextPathLetters))
        let element = try XCTUnwrap(view.element(id: "ring"))
        let box = view.text.box(element, maxWidth: element.frame.width)
        let first = letters.clusters.filter { $0.copy == 0 }
        let second = letters.clusters.filter { $0.copy == 1 }
        XCTAssertEqual(first.count, 8)
        XCTAssertEqual(second.count, 8)
        let sorted = first.map(\.distance).sorted()
        let pens = TextPathLetters.pens(box).values.map { $0.x + $0.advance / 2 }.sorted()
        XCTAssertEqual(sorted[0], pens[0] + 1.5, accuracy: 0.001)
        for c in second {
            XCTAssertEqual(c.layer.position.x, 142 - c.distance, accuracy: 0.001)
            XCTAssertEqual(c.layer.position.y, 316, accuracy: 0.001)
        }
        let topCentre = try XCTUnwrap(first.min { $0.distance < $1.distance })
        XCTAssertEqual(topCentre.layer.position.x, 142 + topCentre.distance, accuracy: 0.001)
        let (_, baselineWindow, baselineLayer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("UQAR EBVW").font(size: 13).monospaced().id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34, offset: 108, repeat: 2, tracking: 3)
        }
        """)
        let baseline = try XCTUnwrap((LoomMacKeptPaint(baselineLayer) as? TextPathLetters)?.clusters.filter { $0.copy == 0 }.min { $0.distance < $1.distance })
        let lineBox = box.size.height / CGFloat(box.lines.count)
        let centredDrop = topCentre.layer.anchorPoint.y * topCentre.layer.bounds.height
        let baselineDrop = baseline.layer.anchorPoint.y * baseline.layer.bounds.height
        XCTAssertEqual(centredDrop - baselineDrop, lineBox / 2 - box.origins[0].y, accuracy: 0.001)
        _ = baselineWindow
        _ = window
    }

    func testRebuildKeepsTheDistanceAlreadyTravelled() throws {
        TextLayer.reducesMotion = { false }
        let (view, window, layer) = try render("""
        state tint = "#000000"
        ZStack(alignment: .topLeading) {
            Text("UQAR EBVW").font(size: 13).color(tint).id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34, speed: 18)
        }
        on recolor() { tint = "#FF0000" }
        """)
        let old = try XCTUnwrap((LoomMacKeptPaint(layer) as? TextPathLetters))
        let spec = try XCTUnwrap(old.placed)
        Thread.sleep(forTimeInterval: 0.3)
        let travelled = try XCTUnwrap(old.travelled(spec))
        XCTAssertGreaterThan(travelled, 18 * 0.25)
        view.runtime.handle("recolor", [])
        view.updateNow()
        let rebuilt = try XCTUnwrap((LoomMacKeptPaint(layer) as? TextPathLetters))
        XCTAssertFalse(rebuilt === old)
        XCTAssertGreaterThanOrEqual(rebuilt.carried, travelled)
        XCTAssertLessThan(rebuilt.carried, travelled + 18)
        let move = try XCTUnwrap(rebuilt.clusters[0].layer.animation(forKey: TextPathLetters.animationKey))
        XCTAssertEqual(move.timeOffset, CFTimeInterval((rebuilt.clusters[0].distance + rebuilt.carried) / 18), accuracy: 0.0001)
        _ = window
    }

    func testAnimationsStartOnTheLayersOwnClock() throws {
        TextLayer.reducesMotion = { false }
        let (view, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("AB").id("ring").alongPath(rect: [0, 0, 100, 100], speed: 10)
        }
        """)
        let letters = try XCTUnwrap((LoomMacKeptPaint(layer) as? TextPathLetters))
        let move = try XCTUnwrap(letters.clusters[0].layer.animation(forKey: TextPathLetters.animationKey))
        let local = letters.container.convertTime(CACurrentMediaTime(), from: nil)
        XCTAssertEqual(move.beginTime, local, accuracy: 0.5)
        XCTAssertTrue(letters.clusters[0].layer.repeatsForever(TextPathLetters.animationKey))
        _ = (view, window)
    }

    func testTextStaysVisibleWhenThePathLettersCannotBeBuilt() throws {
        TextLayer.reducesMotion = { true }
        let long = String(repeating: "abcdefghij", count: 210)
        let (_, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("\(long)").id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34)
        }
        """)
        XCTAssertNil((LoomMacKeptPaint(layer) as? TextPathLetters))
        XCTAssertNotNil(layer.contents)
        XCTAssertNotEqual(layer.opacity, 0)
        _ = window
    }

    func testPausingTheViewStopsTheDistanceAndResumesFromIt() throws {
        TextLayer.reducesMotion = { false }
        let (view, window, layer) = try render("""
        ZStack(alignment: .topLeading) {
            Text("UQAR").id("ring").alongPath(rect: [0, 0, 284, 316], radius: 34, speed: 18)
        }
        """)
        let letters = try XCTUnwrap((LoomMacKeptPaint(layer) as? TextPathLetters))
        let spec = try XCTUnwrap(letters.placed)
        let root = try XCTUnwrap(view.layer)
        root.pauseAnimations()
        let paused = try XCTUnwrap(letters.travelled(spec))
        Thread.sleep(forTimeInterval: 0.3)
        XCTAssertEqual(try XCTUnwrap(letters.travelled(spec)), paused, accuracy: 0.01)
        root.resumeAnimations()
        XCTAssertEqual(try XCTUnwrap(letters.travelled(spec)), paused, accuracy: 0.5)
        _ = window
    }

    func testAnAbsurdPathRectFallsBackToTheBounds() throws {
        TextLayer.reducesMotion = { false }
        let (view, _, layer) = try render("""
        state width = 100.0
        ZStack(alignment: .topLeading) {
            Text("around").id("ring").frame(width: 200, height: 100).alongPath(rect: [0, 0, width, 100], speed: 20)
        }
        """)
        view.runtime.set("width", .double(1e300))
        view.updateNow()
        let letters = try XCTUnwrap((LoomMacKeptPaint(layer) as? TextPathLetters))
        XCTAssertFalse(letters.clusters.isEmpty)
        XCTAssertTrue(letters.clusters.allSatisfy { $0.layer.position.x.isFinite && $0.layer.position.x <= 200 })
    }
}

import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class MeasureCacheTests: XCTestCase {
    final class WordMeasurer: TextMeasurer {
        var calls = 0
        var onText: ((Element, CGFloat) -> Void)?

        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
            calls += 1
            onText?(element, maxWidth)
            let size = element.effectiveFont.size ?? 13
            let advance = size / 2
            var lines: CGFloat = 1, line: CGFloat = 0, widest: CGFloat = 0
            for word in element.style.text.split(separator: " ") {
                let w = CGFloat(word.count) * advance
                if line == 0 {
                    line = w
                } else if line + advance + w <= maxWidth {
                    line += advance + w
                } else {
                    widest = max(widest, line)
                    lines += 1
                    line = w
                }
            }
            widest = max(widest, line)
            return CGSize(width: min(widest, maxWidth).rounded(.up), height: lines * (size + 4))
        }

        func imageSize(_ element: Element) -> CGSize { CGSize(width: 20, height: 20) }
    }

    func testElementStaysWithinItsMallocClass() {
        #if canImport(ObjectiveC)
        XCTAssertLessThanOrEqual(class_getInstanceSize(Element.self), 592)
        #endif
    }

    func testTheMostRecentAnswerStaysInline() throws {
        let runtime = try loomRuntime("""
        VStack { Text("one two three four five six") }
        """)
        let engine = LoomHostLayout(measurer: WordMeasurer())
        let stack: Element = runtime.root
        let p1 = CGSize(width: 60, height: CGFloat.infinity)
        let p2 = CGSize(width: 90, height: CGFloat.infinity)
        let p3 = CGSize(width: 120, height: CGFloat.infinity)
        let p4 = CGSize(width: 150, height: CGFloat.infinity)
        let a1 = engine.probe(runtime, stack, p1), a2 = engine.probe(runtime, stack, p2), a3 = engine.probe(runtime, stack, p3)
        XCTAssertNotEqual(a1, a3)
        let measured = engine.measureCount
        XCTAssertEqual(engine.probe(runtime, stack, p1), a1)
        XCTAssertEqual(engine.probe(runtime, stack, p3), a3)
        XCTAssertEqual(engine.probe(runtime, stack, p2), a2)
        XCTAssertEqual(engine.measureCount, measured)
        _ = engine.probe(runtime, stack, p4)
        let afterFourth = engine.measureCount
        XCTAssertEqual(engine.probe(runtime, stack, p2), a2)
        XCTAssertEqual(engine.probe(runtime, stack, p3), a3)
        XCTAssertEqual(engine.measureCount, afterFourth, "the two most recent older answers survive")
        XCTAssertEqual(engine.probe(runtime, stack, p1), a1)
        XCTAssertGreaterThan(engine.measureCount, afterFourth, "the least recent answer was evicted")
    }

    func testPlacementMeasuresATextAgainAtAnotherWidth() throws {
        let runtime = try loomRuntime("""
        VStack { Text("some words to wrap").frame(maxWidth: .infinity) }
        """)
        let measurer = WordMeasurer()
        let engine = LoomHostLayout(measurer: measurer)
        var placed: [CGFloat] = []
        measurer.onText = { _, w in placed.append(w) }
        engine.placePage(runtime, in: CGSize(width: 300, height: 800))
        XCTAssertEqual(placed, [300], "measured once, placed at the measured width")
        placed = []
        engine.placePage(runtime, in: CGSize(width: 40, height: 800))
        XCTAssertEqual(placed, [40])
        placed = []
        engine.placePage(runtime, in: CGSize(width: 300, height: 800))
        XCTAssertEqual(placed, [], "the size at 300 is still known")
    }
}

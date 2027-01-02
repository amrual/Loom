@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class QuoteTests: XCTestCase {
    private func run(_ source: String, _ steps: [String] = [], drawn: @escaping (Screen) -> Void = { _ in }) throws -> (screen: Screen, events: [String]) {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: CGSize(width: 200, height: 200), state: [:])
        var events: [String] = []
        screen.emitted = { events.append(([$0] + $1.map(\.text)).joined(separator: " ")); return true }
        XCTAssertTrue(try runLed(screen, Options(["quote.loom", "--scale", "1"] + steps + ["--shot", temporaryFile(".png").path])))
        drawn(screen)
        return (screen, events)
    }

    private func span(_ text: String, quote id: String? = nil) -> String {
        "[\"text\": \"\(text)\"" + (id.map { ", \"quote\": [\"id\": \"\($0)\"]" } ?? "") + "]"
    }

    func testAQuoteWithoutRoomForALineIsLaidOutAgainInAWiderPlace() throws {
        var kept: [Bool?] = [], lines: [Int?] = []
        _ = try run("ZStack { Text(spans: [\(span("word", quote: "q"))]).font(size: 13).fillWidth() Image(\"probe\").frame(width: 1, height: 1) }") { screen in
            guard kept.isEmpty, let text = screen.hit(CGPoint(x: 100, y: 100), { $0.kind == .text })?.element else { return }
            for width in [20, 200] as [CGFloat] {
                _ = screen.type.measureText(text, maxWidth: width)
                lines.append(ElementText.measured(text)?.lines)
                kept.append(screen.type.textBrokeLines(text))
            }
        }
        XCTAssertEqual(lines, [0, 1])
        XCTAssertEqual(kept, [nil, false])
    }
}

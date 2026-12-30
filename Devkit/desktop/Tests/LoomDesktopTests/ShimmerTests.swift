@testable import LoomRenderer
import LoomCore
import XCTest

final class ShimmerTests: XCTestCase {
    func testFramesAreAskedForWhileABandMovesOnScreen() throws {
        func frame(_ options: String = "", _ modifiers: String = "", at time: Double) throws -> Double? {
            let light = "Rect().gradient(type: \"shimmer\", colors: [\"#dddddd\", \"#ffffff\"]\(options)).frame(width: 60, height: 60)\(modifiers)"
            let stage = try PaintStage("ZStack { \(light) }.frame(width: 200, height: 200)", CGSize(width: 200, height: 200))
            stage.paper = .clear
            let wake = stage.frame(time)
            XCTAssertTrue(stage.screen.drawsRustPage)
            return wake
        }
        XCTAssertEqual(try frame(at: 1.2), 1.0 / 60, "it moves for ever, at its own pace")
        XCTAssertEqual(try frame(", static: true", at: 1.2), 1.0 / 60)
        XCTAssertEqual(try frame(", static: true", at: 2), 1, "a resting one asks for its next start")
        XCTAssertNil(try frame("", ".offset(x: 135)", at: 1.2))
    }

    func testTheHostMovesTheBandWithoutTheScreen() throws {
        let light = "Rect().gradient(type: \"shimmer\", colors: [\"#dddddd\", \"#ff0000\"], band: 40", whole = ".frame(width: 100, height: 40)"
        for mark in [
            "\(light))\(whole)", "\(light), vertical: true)\(whole)", "\(light), static: true)\(whole)", "\(light), outside: \"#0000ff\").cornerRadius(12)\(whole)",
            "ZStack { \(light))\(whole) }.cornerRadius(12).clip()",
            "ScrollView { VStack(spacing: 0) { Rect().frame(width: 100, height: 20); \(light)).cornerRadius(8)\(whole) } }\(whole)"
        ] {
            let stage = try PaintStage(mark, CGSize(width: 100, height: 40))
            stage.paper = .clear
            let before = try stage.shot(1.5), page = try XCTUnwrap(stage.screen.hostedPage, mark)
            XCTAssertEqual(page.nextWake(includingParts: true), 1.0 / 60, mark)
            let step = try stage.nativePageStep()
            let moved = try paintedData(stage.size) { _ in XCTAssertEqual(step(0.3) ?? -1, mark.contains("static") ? 1.2 : 1.0 / 60, accuracy: 1e-9, mark) }
            XCTAssertNotEqual(moved, before, mark)
            XCTAssertEqual(moved, try stage.shot(1.8), mark)
        }
    }
}

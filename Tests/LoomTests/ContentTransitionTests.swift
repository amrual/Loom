import LoomCore
import XCTest

final class ContentTransitionTests: XCTestCase {
    private func text(_ name: String, _ old: String = "3", _ new: String = "12", reduced: Bool = false) -> LoomContentTransition? {
        LoomContentTransition.text(name, from: old, to: new, reducesMotion: reduced)
    }

    func testTextKindsUseTheRendererDirectionsAndDurations() throws {
        for name in ["fade", "textMorph", "fadeWithDefaultTiming", "numeric", "push", "pushDown", "pushUp"] {
            let swap = try XCTUnwrap(text(name))
            XCTAssertEqual(swap.move, name == "pushUp" ? .push(from: .top) : name.hasPrefix("push") ? .push(from: .bottom) : .fade, name)
            XCTAssertEqual(swap.duration, 0.22, name)
            XCTAssertTrue(swap.easesOut, name)
        }
        XCTAssertEqual(text("stream")?.move, .fade)
        XCTAssertEqual(text("stream")?.duration, 0.14)
        XCTAssertEqual(text("pushNumeric")?.move, .push(from: .bottom))
        XCTAssertEqual(text("pushNumeric")?.duration, 0.2)
        XCTAssertEqual(text("pushNumeric", "1,000", "999")?.move, .push(from: .top))
        XCTAssertEqual(text("pushNumeric", "-3", "\u{2212}4")?.move, .push(from: .top))
        XCTAssertNil(text("pushNumeric", "one", "two"))
        XCTAssertNil(text("pushNumeric", "05", "5"))
        XCTAssertNil(text(""))
        XCTAssertNil(text("push", "same", "same"))
    }

    func testPushNumericReadsTheSignBehindADirectionMark() {
        for mark in ["\u{200E}", "\u{200F}", "\u{061C}"] {
            XCTAssertEqual(text("pushNumeric", "\(mark)-6", "\(mark)-5")?.move, .push(from: .bottom), mark)
            XCTAssertEqual(text("pushNumeric", "\(mark)-5", "\(mark)-6")?.move, .push(from: .top), mark)
            XCTAssertEqual(text("pushNumeric", "\(mark)\u{2212}\u{6F5}", "\u{6F1}")?.move, .push(from: .bottom), mark)
            XCTAssertEqual(text("pushNumeric", "\(mark)-3", "3")?.move, .push(from: .bottom), mark)
            XCTAssertEqual(text("pushNumeric", "3", "\(mark)-3")?.move, .push(from: .top), mark)
            XCTAssertEqual(text("pushNumeric", "\(mark)5", "\(mark)6")?.move, .push(from: .bottom), mark)
        }
    }

    func testReducedMotionLeavesTheChoiceToTheDocument() {
        for name in ["push", "pushDown", "pushUp", "fade", "textMorph"] { XCTAssertEqual(text(name, reduced: true), text(name), name) }
        XCTAssertNil(text("pushNumeric", reduced: true))
        XCTAssertNil(text("stream", reduced: true))
    }
}

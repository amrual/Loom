import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TextFieldBaselineTests: XCTestCase {
    func testSingleLineFieldBaselinesRespectVerticalMargins() throws {
        let view = try rendered(Self.fixture("field-baseline-margins"), width: 400, height: 100)
        let label = try XCTUnwrap(view.element(id: "label"))
        let labelBaseline = label.frame.minY + (try XCTUnwrap(view.text.box(label, maxWidth: label.frame.width).origins.first?.y))
        for id in ["plain", "balanced", "top", "bottom"] {
            let element = try XCTUnwrap(view.element(id: id))
            let baseline = try XCTUnwrap(view.text.fieldBaseline(element, height: element.frame.height))
            XCTAssertEqual(element.frame.minY + baseline, labelBaseline, accuracy: 0.1, id)
        }
    }
}

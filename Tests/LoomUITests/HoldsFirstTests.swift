import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class HoldsFirstTests: XCTestCase {
    private let first = FakeImageSource.image("peer:a"), second = FakeImageSource.image("peer:bb"), third = FakeImageSource.image("peer:ccc")

    private func stage(_ modifiers: String) throws -> (LoomMacPageView, FakeImageSource, CALayer) {
        let source = FakeImageSource()
        source.synchronous = false
        let view = try rendered("state name = \"peer:one\"\nstate hold = true\nstate side = 40\nVStack { Image(name).frame(width: side, height: side)\(modifiers).id(\"i\") }", width: 100, height: 100, images: source, trust: .app)
        return (view, source, try XCTUnwrap(view.attachmentLayer(id: "i")))
    }

    private func shown(_ layer: CALayer) -> CGImage? { layer.contents.map { $0 as! CGImage } }

    func testLaterPicturesWaitUntilTheModifierIsOff() throws {
        for effect in ["", ".layerEffect(\"grayscale\", 1)"] {
            let (view, source, layer) = try stage(".holdsFirst(hold)" + effect)
            let load = try XCTUnwrap(source.loads.last)
            load.update(nil, false)
            load.update(first, false)
            XCTAssertTrue(shown(layer) === first)
            load.update(second, true)
            load.update(third, true)
            XCTAssertTrue(shown(layer) === first, "held \(effect)")
            set(view, "side", 44)
            try XCTUnwrap(source.loads.last).update(second, false)
            XCTAssertTrue(shown(layer) === first, "a new size of the same name is held too")
            set(view, "hold", .bool(false))
            XCTAssertTrue(shown(layer) === second)
            XCTAssertNil(layer.animation(forKey: "contents"))
            try XCTUnwrap(source.loads.last).update(third, false)
            XCTAssertTrue(shown(layer) === third)
        }
    }

    func testANewNameStartsOver() throws {
        let (view, source, layer) = try stage(".holdsFirst()")
        try XCTUnwrap(source.loads.last).update(first, false)
        set(view, "name", "peer:two")
        let load = try XCTUnwrap(source.loads.last)
        load.update(second, false)
        XCTAssertTrue(shown(layer) === second)
        load.update(third, false)
        XCTAssertTrue(shown(layer) === second)
    }

    func testWithoutItEveryDeliveryShows() throws {
        let (_, source, layer) = try stage("")
        let load = try XCTUnwrap(source.loads.last)
        for image in [first, second, third] {
            load.update(image, false)
            XCTAssertTrue(shown(layer) === image)
        }
    }
}

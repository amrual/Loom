import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class NativeSnapshotTests: XCTestCase {
    func testDetachedSnapshotSamplesElapsedKeyframesWithoutAnotherUpdate() throws {
        let doc = try LoomCompiler.compile(##"Rect().fill("#ff0000").frame(width: 20, height: 20).keyframes(width: [2, 20], opacity: [0, 1], duration: 1)"##)
        let view = openPage(document: doc, frame: CGRect(x: 0, y: 0, width: 20, height: 20), trust: .app)
        _ = view.display.advance(to: Date().timeIntervalSince1970 + 2)
        XCTAssertEqual(pixel(try XCTUnwrap(view.snapshotImage(scale: 1)), 16, 10), [255, 0, 0, 255])
        XCTAssertEqual(view.frameClock.subscriberCount, 0)
    }

    private func pixel(_ image: CGImage, _ x: Int, _ y: Int) -> [UInt8] {
        let i = (y * image.width + x) * 4, out = bytes(image)
        return Array(out[i..<(i + 4)])
    }

    func testDetachedSnapshotIncludesTheLastPageUpdate() throws {
        let view = openPage(document: try LoomCompiler.compile("state ink = \"#ff0000\"\nRect().fill(ink).frame(width: 20, height: 20)"), frame: CGRect(x: 0, y: 0, width: 20, height: 20), trust: .app)
        XCTAssertEqual(pixel(try XCTUnwrap(view.snapshotImage(scale: 1)), 10, 10), [255, 0, 0, 255])
        view.set("ink", "#0000ff"); view.updateNow()
        XCTAssertEqual(pixel(try XCTUnwrap(view.snapshotImage(scale: 1)), 10, 10), [0, 0, 255, 255])
    }
}

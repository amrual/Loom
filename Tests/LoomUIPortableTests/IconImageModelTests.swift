import CLoomBridge
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class IconImageModelTests: XCTestCase {
    private final class Mask: LoomIconPixels {
        let pixelsWide: Int
        let pixelsHigh: Int
        init(_ side: Int) { (pixelsWide, pixelsHigh) = (side, side) }
    }

    private final class Raster {}
    private typealias Model = LoomIconImageModel<Mask, Raster>

    private func model() throws -> Model {
        let model = Model()
        model.start(.init(vector: try LoomSVG.compile("<svg viewBox='0 0 9 9'/>").vector, scaling: .raster, raster: Raster()))
        return model
    }

    func testEachScaleIsDrawnOnce() throws {
        let model = try model()
        var drawn: [Int] = []
        for scale in [2, 1, 2, 3, 0, 1] {
            model.prepare(scale: scale) { source in
                XCTAssertEqual(source.scaling, .raster)
                drawn.append(scale)
                return .mask(Mask(16 * scale))
            }
        }
        XCTAssertEqual(drawn, [2, 1])
        XCTAssertEqual(model.scales, [1, 2])
    }

    func testAFailedPictureIsTriedAgainAndAnImageWithoutAVectorHoldsNothing() throws {
        let model = try model()
        model.prepare(scale: 2) { _ in nil }
        XCTAssertEqual(model.scales, [])
        model.prepare(scale: 2) { _ in .colored }
        XCTAssertEqual(model.scales, [2])
        let empty = Model()
        empty.prepare(scale: 1) { _ in
            XCTFail("there is nothing to draw")
            return .colored
        }
        XCTAssertEqual(empty.scales, [])
    }

    func testAMaskStandsForThePictureOfItsPixelSize() throws {
        let model = try model()
        let small = Mask(16)
        model.prepare(scale: 1) { _ in .mask(small) }
        model.prepare(scale: 2) { _ in .colored }
        XCTAssertTrue(model.mask(width: 16, height: 16) === small)
        XCTAssertNil(model.mask(width: 32, height: 32), "a coloured picture has no mask")
        XCTAssertNil(model.mask(width: 0, height: 0), "a picture that matches the device has no pixels of its own")
    }

    func testChoosingAPictureCanPrepareScalesOnTheSameThread() throws {
        let model = try model()
        let scales: [Int] = model.exclusively {
            var icon = LoomIconRequest()
            icon.action = LoomIconScales
            _ = loom_picture_layer_open(.init(), 1, false, nil, &icon)
            for scale in icon.first...icon.last { model.prepare(scale: scale) { _ in .colored } }
            return model.scales
        }
        XCTAssertEqual(scales, [1, 2])
    }

    func testScalesPreparedFromManyThreadsAreDrawnOnce() throws {
        let model = try model()
        let count = NSLock()
        var drawn = 0
        DispatchQueue.concurrentPerform(iterations: 32) { index in
            model.prepare(scale: index % 2 + 1) { _ in
                count.lock()
                drawn += 1
                count.unlock()
                return .mask(Mask(16))
            }
        }
        XCTAssertEqual(drawn, 2)
        XCTAssertEqual(model.scales, [1, 2])
    }

    func testAColouredPictureLivesOnlyWhileSomeoneHoldsIt() {
        let memo = LoomWeakMemo<Picture>()
        var made = 0
        func make() -> Picture? {
            made += 1
            return Picture()
        }
        var held = memo.value(make)
        XCTAssertTrue(memo.value(make) === held)
        XCTAssertEqual(made, 1)
        XCTAssertTrue(memo.isHeld)
        held = nil
        XCTAssertFalse(memo.isHeld)
        XCTAssertNil(memo.value { nil })
        held = memo.value(make)
        XCTAssertEqual(made, 2)
    }
}

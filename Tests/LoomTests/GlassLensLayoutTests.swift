import LoomCoreAnimation
import LoomGeometry
import XCTest

final class GlassLensLayoutTests: XCTestCase {
    func testLayerGeometryAndEffectValues() {
        let frame = CGRect(x: 40, y: 20, width: 190, height: 38)
        let layout = LoomGlassLensLayout(frame: frame, progress: 0.25, canvasSize: CGSize(width: 640, height: 400),
                                         scale: 2, renderOutset: 32)

        XCTAssertEqual(layout.surfaceFrame, frame)
        XCTAssertEqual(layout.backdropFrame, CGRect(x: 8, y: -12, width: 254, height: 102))
        XCTAssertEqual(layout.contentBounds, CGRect(x: 0, y: 0, width: 190, height: 38))
        XCTAssertEqual(layout.fieldBounds, CGRect(x: -32, y: -32, width: 254, height: 102))
        XCTAssertEqual(layout.scale, 2)
        XCTAssertEqual(layout.opacity, 0.25)
        XCTAssertEqual(layout.cornerRadius, 19)
        XCTAssertEqual(layout.backdropDisplacement, 2.25)
        XCTAssertEqual(layout.backdropEffectHeight, 300)
        XCTAssertEqual(layout.innerRefractionAmount, -5.7, accuracy: 0.000001)
        XCTAssertEqual(layout.innerRefractionHeight, 3.8, accuracy: 0.000001)
        XCTAssertEqual(layout.shadowAmount, 9.5)
        XCTAssertEqual(layout.aberrationAmount, 2)
        XCTAssertEqual(layout.aberrationOffset, 19 / 0.9, accuracy: 0.000001)
        XCTAssertEqual(layout.edgeStart, -7.6, accuracy: 0.000001)
    }

    func testOutsetStandardizesNegativeDimensionsWithoutChangingOriginalFrames() {
        let frame = CGRect(x: 100, y: 80, width: -50, height: -20)
        let layout = LoomGlassLensLayout(frame: frame, progress: 0, canvasSize: .zero, scale: 1, renderOutset: 32)

        XCTAssertEqual(layout.surfaceFrame, frame)
        XCTAssertEqual(layout.contentBounds, CGRect(x: 0, y: 0, width: -50, height: -20))
        XCTAssertEqual(layout.backdropFrame, CGRect(x: 18, y: 28, width: 114, height: 84))
        XCTAssertEqual(layout.fieldBounds, CGRect(x: -82, y: -52, width: 114, height: 84))
        XCTAssertEqual(layout.cornerRadius, 10)
        XCTAssertEqual(layout.backdropDisplacement, 0)
    }

    func testOutsetExpandsZeroSizedFramesAndProgressIsNotClamped() {
        let frame = CGRect(x: 5, y: 9, width: 0, height: 0)
        let layout = LoomGlassLensLayout(frame: frame, progress: 1.25, canvasSize: .zero, scale: 0, renderOutset: 7)

        XCTAssertEqual(layout.surfaceFrame, frame)
        XCTAssertEqual(layout.contentBounds, .zero)
        XCTAssertEqual(layout.backdropFrame, CGRect(x: -2, y: 2, width: 14, height: 14))
        XCTAssertEqual(layout.fieldBounds, CGRect(x: -7, y: -7, width: 14, height: 14))
        XCTAssertEqual(layout.cornerRadius, 0)
        XCTAssertEqual(layout.opacity, 1.25)
        XCTAssertEqual(layout.scale, 0)
        XCTAssertEqual(layout.backdropDisplacement, 11.25)
    }
}

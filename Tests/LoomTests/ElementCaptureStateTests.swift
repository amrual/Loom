import Foundation
import LoomCore
import LoomGeometry
import XCTest

final class ElementCaptureStateTests: XCTestCase {
    private final class Token {}

    func testKeyPolicyIncludesKindSpecificAndCornerCurveKeys() {
        let plainNoCurve = LoomCaptureKeyPolicy.keys(for: .plain, includeCornerCurve: false)
        XCTAssertEqual(plainNoCurve, LoomCaptureKeyPolicy.plainKeys)
        XCTAssertFalse(plainNoCurve.contains("cornerCurve"))

        let plainWithCurve = LoomCaptureKeyPolicy.keys(for: .plain, includeCornerCurve: true)
        XCTAssertTrue(plainWithCurve.contains("cornerCurve"))
        XCTAssertEqual(plainWithCurve.count, LoomCaptureKeyPolicy.plainKeys.count + 1)

        let shape = LoomCaptureKeyPolicy.keys(for: .shape, includeCornerCurve: true)
        XCTAssertTrue(shape.contains("path"))
        XCTAssertTrue(shape.contains("lineDashPhase"))
        XCTAssertFalse(shape.contains("locations"))

        let gradient = LoomCaptureKeyPolicy.keys(for: .gradient, includeCornerCurve: true)
        XCTAssertTrue(gradient.contains("colors"))
        XCTAssertTrue(gradient.contains("locations"))
        XCTAssertFalse(gradient.contains("path"))
    }

    func testTraversalStopsAtStopLayerAndTracksCopiedCount() {
        let stop = Token()
        let siblingBefore = Token()
        let siblingAfter = Token()
        var traversal = LoomCaptureTraversal(stop: ObjectIdentifier(stop), skipped: [], ancestors: [])

        XCTAssertFalse(traversal.shouldStop(at: ObjectIdentifier(siblingBefore)))
        traversal.recordCopied()
        XCTAssertEqual(traversal.copied, 1)

        XCTAssertTrue(traversal.shouldStop(at: ObjectIdentifier(stop)))
        XCTAssertTrue(traversal.reached)
        XCTAssertTrue(traversal.shouldStop(at: ObjectIdentifier(siblingAfter)))
    }

    func testTraversalExcludesHiddenSkippedAndOffscreenLeavesWithinReach() {
        let stop = Token()
        let ancestor = Token()
        let skipped = Token()
        let leaf = Token()
        let container = Token()

        let traversal = LoomCaptureTraversal(
            stop: ObjectIdentifier(stop),
            skipped: [ObjectIdentifier(skipped)],
            ancestors: [ObjectIdentifier(ancestor)],
            clip: CGRect(x: 0, y: 0, width: 100, height: 100)
        )

        XCTAssertTrue(traversal.excludes(id: ObjectIdentifier(leaf), isHidden: true, bounds: CGRect(x: 0, y: 0, width: 20, height: 20), masksToBounds: false, hasSublayers: false, localClip: CGRect(x: 0, y: 0, width: 100, height: 100)).skip)
        XCTAssertTrue(traversal.excludes(id: ObjectIdentifier(skipped), isHidden: false, bounds: CGRect(x: 0, y: 0, width: 20, height: 20), masksToBounds: false, hasSublayers: false, localClip: CGRect(x: 0, y: 0, width: 100, height: 100)).skip)

        let farRect = CGRect(x: 500, y: 500, width: 20, height: 20)
        let localClip = CGRect(x: 0, y: 0, width: 100, height: 100)

        let ancestorCheck = traversal.excludes(id: ObjectIdentifier(ancestor), isHidden: false, bounds: farRect, masksToBounds: true, hasSublayers: false, localClip: localClip)
        XCTAssertFalse(ancestorCheck.skip)
        XCTAssertEqual(ancestorCheck.clip, localClip)

        XCTAssertTrue(traversal.excludes(id: ObjectIdentifier(leaf), isHidden: false, bounds: farRect, masksToBounds: false, hasSublayers: false, localClip: localClip).skip)
        XCTAssertFalse(traversal.excludes(id: ObjectIdentifier(container), isHidden: false, bounds: farRect, masksToBounds: false, hasSublayers: true, localClip: localClip).skip)
        XCTAssertTrue(traversal.excludes(id: ObjectIdentifier(container), isHidden: false, bounds: farRect, masksToBounds: true, hasSublayers: true, localClip: localClip).skip)

        let withinReach = CGRect(x: 150, y: 0, width: 20, height: 20)
        XCTAssertFalse(traversal.excludes(id: ObjectIdentifier(leaf), isHidden: false, bounds: withinReach, masksToBounds: true, hasSublayers: false, localClip: localClip).skip)

        let noClip = traversal.excludes(id: ObjectIdentifier(leaf), isHidden: false, bounds: farRect, masksToBounds: true, hasSublayers: false, localClip: nil)
        XCTAssertFalse(noClip.skip)
        XCTAssertNil(noClip.clip)
    }

    func testCanvasGeometryComputesCeilPixelsAndLogicalHolderFrame() {
        let pixels = LoomCaptureCanvasGeometry.pixelSize(boundsSize: CGSize(width: 40.2, height: 19.1), scale: 2)
        XCTAssertEqual(pixels.width, 81)
        XCTAssertEqual(pixels.height, 39)

        let holder = LoomCaptureCanvasGeometry.holderFrame(pixelWidth: 80, pixelHeight: 40, scale: 2)
        XCTAssertEqual(holder, CGRect(x: 0, y: 0, width: 40, height: 20))
    }

    func testCanvasPixelSizeRejectsNonfiniteAndUnrepresentableSides() {
        let invalidSides: [CGFloat] = [
            .nan, .infinity, -.infinity, .greatestFiniteMagnitude, -CGFloat(Int.min), CGFloat(Int.min).nextDown
        ]
        for side in invalidSides {
            let invalidWidth = LoomCaptureCanvasGeometry.pixelSize(boundsSize: CGSize(width: side, height: 12), scale: 1)
            XCTAssertEqual(invalidWidth.width, 0)
            XCTAssertEqual(invalidWidth.height, 12)

            let invalidHeight = LoomCaptureCanvasGeometry.pixelSize(boundsSize: CGSize(width: 12, height: side), scale: 1)
            XCTAssertEqual(invalidHeight.width, 12)
            XCTAssertEqual(invalidHeight.height, 0)
        }
    }

    func testCanvasPixelSizeRejectsOverflowAfterScaling() {
        let boundsSize = CGSize(width: CGFloat.greatestFiniteMagnitude, height: 7.25)
        let pixels = LoomCaptureCanvasGeometry.pixelSize(boundsSize: boundsSize, scale: 2)
        XCTAssertEqual(pixels.width, 0)
        XCTAssertEqual(pixels.height, 15)
    }

    func testCanvasPixelSizePreservesRepresentableIntegerLimits() {
        let lower = CGFloat(Int.min)
        let upper = (-lower).nextDown
        let pixels = LoomCaptureCanvasGeometry.pixelSize(boundsSize: CGSize(width: lower, height: upper), scale: 1)
        XCTAssertEqual(pixels.width, Int.min)
        XCTAssertEqual(pixels.height, Int(exactly: upper))
    }
}

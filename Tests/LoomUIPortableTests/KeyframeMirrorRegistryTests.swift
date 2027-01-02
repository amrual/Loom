import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class KeyframeMirrorRegistryTests: XCTestCase {
    private final class MockTarget: LoomKeyframeTarget {
        var applied: [(frames: LoomKeyframes, options: LoomKeyframeMirrorOptions)] = []
        func applyKeyframes(_ k: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) {
            applied.append((k, options))
        }
        func removeKeyframes() {}
    }

    #if LOOM_PORTABLE
    func testThePageLimitsPlayedKeyframesByItsTrust() throws {
        for (trust, limits) in [(LoomTrust.untrusted, (10.0, Float(100), 30.0)), (.app, (600, .infinity, 200))] {
            let source = "Rect().frame(width: 10, height: 10).keyframes(opacity: [1, 0], duration: 0.3).id(\"fade\")"
            let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }),
                                frame: CGRect(x: 0, y: 0, width: 50, height: 50), trust: trust)
            let target = MockTarget()
            XCTAssertFalse(view.playKeyframes(of: "missing", onto: target))
            XCTAssertTrue(view.playKeyframes(of: "fade", onto: target, flipped: false, holdsLastFrame: true, completesWhenCut: true))
            let options = try XCTUnwrap(target.applied.first?.options)
            XCTAssertEqual(options.maximumDuration, limits.0)
            XCTAssertEqual(options.maximumRepeats, limits.1)
            XCTAssertEqual(options.maximumBlur, limits.2)
            XCTAssertFalse(options.flipped)
            XCTAssertTrue(options.holdsLastFrame)
            XCTAssertTrue(options.completesWhenCut)
        }
    }
    #endif
}

import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

@MainActor
final class SampledKeyframesTests: LoomUITestCase {
    override func tearDown() {
        TextLayer.reducesMotion = { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }
        super.tearDown()
    }

    private func make(_ source: String, trust: LoomTrust = .app) throws -> (LoomMacPageView, LoomFrameClock) {
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = openPage(document: doc, theme: .light, frame: NSRect(x: 0, y: 0, width: 300, height: 120), trust: trust, rendersInitially: false)
        let clock = view.frameClock
        clock.useManualTime(period: 0.01)
        keepWindow(view, style: [.titled])
        view.updateNow()
        return (view, clock)
    }

    private func pair(_ tracks: String, sampled: Bool = true) -> String {
        """
        ZStack(alignment: .topLeading) {
            Text("").font(size: 20).frame(width: 40, height: 30).offset(x: 10, y: 20).opacity(0).keyframes(\(tracks), sampled: \(sampled)).id("s")
            Text("").font(size: 20).frame(width: 40, height: 30).offset(x: 10, y: 20).opacity(0).keyframes(\(tracks)).id("c")
        }
        """
    }

    private let rain = "text: [\"\", \"A\", \"B\", \"B\", \"C\", \"\"], y: [20, 4, 9, 30, 12, 20], opacity: [0, 0.2, 1, 0.6, 0.3, 0], times: [0, 0.1, 0.3, 0.55, 0.8, 1], duration: 0.5, curve: \"linear\", since: 1"

    func testReduceMotionLeavesTheTextToItsModelAndSamplesTheRest() throws {
        TextLayer.reducesMotion = { true }
        let (view, clock) = try make(pair(rain))
        let sampled = try XCTUnwrap(view.attachmentLayer(id: "s"))
        for _ in 0 ..< 20 { clock.advanceManual(to: clock.frameTarget + clock.framePeriod) }
        XCTAssertNil(sampled.animation(forKey: "loom.kf.text"))
    }

    func testSoftwareSnapshotsKeepTheCoreAnimationPath() throws {
        try LoomPlatformView.withSoftwareSnapshot {
            let (view, _) = try make(pair(rain))
            XCTAssertNotNil(try XCTUnwrap(view.attachmentLayer(id: "s")).animation(forKey: "loom.kf.y"))
        }
    }

    func testCopiesDrawWhatSeparateCopyElementsDrew() throws {
        let keys = [0, 0.2, 0.5, 0.8, 1.0], ys = [10.0, 4, 6, 9, 10], spacing = [0.0, 6, 4, 2, 0], counts = [0.0, 4, 3, 2, 0], alpha = [0.0, 1, 0.8, 0.5, 0]
        let weights: [[Double]] = [[0.8], [0.8], [0.8, 0], [0.8, 0.9, 0], [0.8, 1.1, 0.3, 0]]
        let texts = "[\"\", \"A\", \"B\", \"C\", \"\"]"
        let list: ([Double]) -> String = { "[" + $0.map { String($0) }.joined(separator: ", ") + "]" }
        func copy(_ i: Int) -> (y: [Double], opacity: [Double]) {
            (keys.indices.map { j in
                let n = Int(counts[j])
                return ys[j] - (n > 1 ? spacing[j] * min(1, Double(i) / Double(n - 1)) : 0)
            }, keys.indices.map { j in
                let n = Int(counts[j])
                return n > i && n < weights.count && i < weights[n].count ? alpha[j] * weights[n][i] : 0
            })
        }
        let references = (1 ... 2).map { i in
            "Text(\"\").font(size: 20).color(.secondary).frame(width: 40, height: 30).offset(y: 10).opacity(0).keyframes(text: \(texts), y: \(list(copy(i).y)), opacity: \(list(copy(i).opacity)), times: \(list(keys)), duration: 1, curve: \"linear\", since: 1, sampled: true).id(\"c\(i)\")"
        }.joined(separator: "\n")
        let source = """
        ZStack(alignment: .topLeading) {
            Text("").font(size: 20).frame(width: 40, height: 30).offset(y: 10).opacity(0).keyframes(text: \(texts), y: \(list(ys)), opacity: \(list(alpha.map { $0 * 0.8 })), times: \(list(keys)), duration: 1, curve: "linear", since: 1, sampled: true,
                copies: ["count": 3, "spacing": \(list(spacing)), "counts": \(list(counts)), "alpha": \(list(alpha)), "weights": [[0.8], [0.8], [0.8, 0], [0.8, 0.9, 0], [0.8, 1.1, 0.3, 0]], "color": "secondary"]).id("g")
            Text("").font(size: 20).frame(width: 40, height: 30).offset(y: 10).opacity(0).keyframes(text: \(texts), y: \(list(ys)), opacity: \(list(alpha.map { $0 * 0.8 })), times: \(list(keys)), duration: 1, curve: "linear", since: 1, sampled: true).id("c0")
            \(references)
        }
        """
        let (view, clock) = try make(source)
        let group = try XCTUnwrap(view.attachmentLayer(id: "g"))
        let parts = try XCTUnwrap(group.sublayers?.filter { !($0 is LoomLayer) })
        XCTAssertEqual(parts.count, 3)
        func translation(_ l: CALayer) -> Double { (l.value(forKeyPath: "transform.translation.y") as? NSNumber)?.doubleValue ?? .nan }
        for frame in 1 ... 95 {
            clock.advanceManual(to: clock.frameTarget + clock.framePeriod)
            for i in 0 ... 2 {
                let reference = try XCTUnwrap(view.attachmentLayer(id: "c\(i)"))
                XCTAssertEqual(parts[i].opacity, reference.opacity, accuracy: 1e-5, "opacity \(i) at \(frame)")
                XCTAssertEqual(translation(group) + translation(parts[i]), translation(reference), accuracy: 1e-6, "y \(i) at \(frame)")
                XCTAssertTrue((parts[i].contents as AnyObject?) === (reference.contents as AnyObject?), "frame \(i) at \(frame)")
            }
        }
        for _ in 0 ..< 10 { clock.advanceManual(to: clock.frameTarget + clock.framePeriod) }
        XCTAssertTrue(parts.allSatisfy { $0.superlayer == nil })
        XCTAssertEqual(group.opacity, 0)
    }
}

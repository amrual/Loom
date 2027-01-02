import LoomCore
import QuartzCore
import XCTest
@testable import LoomUI

final class ContentSwapTests: XCTestCase {
    private let size = CGSize(width: 100, height: 80), place = CGRect(x: 35, y: 30, width: 30, height: 20)
    private let blue = CGColor(srgbRed: 0, green: 0, blue: 1, alpha: 1), red = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 0.5)

    private func stage() throws -> SurfacePixelProbe {
        let probe = try SurfacePixelProbe(size: size, scale: 1)
        probe.root.backgroundColor = CGColor(srgbRed: 1, green: 1, blue: 1, alpha: 1)
        probe.root.isGeometryFlipped = true
        return probe
    }

    private typealias Pose = (x: Double, y: Double, opacity: Double)

    private func still(_ sides: [(ink: CGColor, pose: Pose?)]) throws -> [UInt8] {
        let probe = try stage()
        for side in sides {
            let layer = CALayer()
            layer.frame = place.offsetBy(dx: side.pose?.x ?? 0, dy: side.pose?.y ?? 0)
            layer.backgroundColor = side.ink
            layer.opacity = Float(side.pose?.opacity ?? 1)
            probe.root.addSublayer(layer)
        }
        return try probe.pixels()
    }

    private func mixed(_ old: [UInt8], _ new: [UInt8], _ progress: Double) -> [UInt8] {
        zip(old, new).map { (old: UInt8, new: UInt8) -> UInt8 in
            let value: Double = Double(old) * (1 - progress) + Double(new) * progress
            return UInt8(value.rounded())
        }
    }

    private func moments(of transition: CATransition, at shares: [Double]) throws -> [[UInt8]] {
        let probe = try stage(), layer = CALayer()
        (probe.root.speed, probe.root.timeOffset) = (0, 1)
        layer.frame = place
        layer.backgroundColor = blue
        probe.root.addSublayer(layer)
        _ = try probe.pixels()
        LoomLayerTransaction.begin(animated: false)
        layer.backgroundColor = red
        layer.add(transition, forKey: kCATransition)
        LoomLayerTransaction.commit()
        return try shares.map { share in
            probe.root.timeOffset = 1 + share * transition.duration
            return try probe.pixels()
        }
    }

    private func furthest(_ one: [UInt8], _ other: [UInt8]) -> Int { zip(one, other).lazy.map { abs(Int($0) - Int($1)) }.max() ?? 0 }

    func testCoreAnimationShowsTheSharedPoses() throws {
        let shares = [0.1, 0.3, 0.45, 0.8]
        let old = try still([(blue, nil)]), new = try still([(red, nil)])
        XCTAssertGreaterThan(furthest(old, new), 100)
        let cases: [(CATransitionType, CATransitionSubtype?, Double, Double, Double)] = [
            (.fade, nil, 0.22, 0, 0),
            (.push, .fromTop, 0.22, 0, 1),
            (.push, .fromBottom, 0.22, 0, -1),
            (.fade, nil, 0.18, 0, 0),
            (.push, .fromLeft, 0.18, -1, 0),
            (.push, .fromRight, 0.18, 1, 0),
            (.moveIn, .fromTop, 0.18, 0, 1)
        ]
        let positions = [(5.0, 3.0), (13.0, 9.0), (19.0, 13.0), (28.0, 19.0)]
        for (type, side, duration, x, y) in cases {
            let transition = CATransition()
            transition.type = type
            transition.subtype = side
            transition.duration = duration
            let eased = type != .fade || duration == 0.22
            if eased { transition.timingFunction = CAMediaTimingFunction(name: .easeOut) }
            let timing = LoomCurve(kind: .timing(eased ? "easeOut" : "linear"), duration: duration, delay: 0)
            for (i, shown) in try moments(of: transition, at: shares).enumerated() {
                let progress = timing.progress(at: shares[i] * duration)
                let (dx, dy) = positions[i]
                let expected: [UInt8]
                if type == .fade {
                    expected = mixed(old, new, progress)
                } else {
                    let entering: Pose = (x * (30 - dx), y * (20 - dy), min(1, 2 * progress))
                    let leaving: Pose = (type == .moveIn ? 0 : -x * dx, type == .moveIn ? 0 : -y * dy, min(1, 2 * (1 - progress)))
                    expected = try still(type == .push ? [(red, entering), (blue, leaving)] : [(blue, leaving), (red, entering)])
                }
                XCTAssertLessThanOrEqual(furthest(shown, expected), 2, "\(type) \(shares[i])")
            }
        }
    }
}

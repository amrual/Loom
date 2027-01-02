@testable import LoomCore
import LoomGeometry
import XCTest

final class HostedMotionPlanTests: XCTestCase {
    private let size = CGSize(width: 80, height: 30)

    func testAViewScalesAroundItsMiddleOrItsPivot() {
        func shift(_ anchor: CGPoint, pivot: CGPoint? = nil) -> CGPoint {
            let scaled = LoomNativeMotion.scaledTransform(0.5, size: size, anchor: anchor, pivot: pivot)
            XCTAssertEqual([scaled.m11, scaled.m22], [0.5, 0.5])
            return CGPoint(x: scaled.m41, y: scaled.m42)
        }
        XCTAssertEqual(shift(CGPoint(x: 0.5, y: 0.5)), .zero)
        XCTAssertEqual(shift(.zero), CGPoint(x: 20, y: 7.5))
        XCTAssertEqual(shift(CGPoint(x: 0.5, y: 0), pivot: CGPoint(x: 80, y: 30)), CGPoint(x: 20, y: 15))
    }

    func testABrokenMotionOfAHostedViewIsRefused() throws {
        func curve(_ timing: String, _ points: [Value]? = nil) -> Value {
            .record(["duration": .double(0.4), "delay": .double(0.1), "timing": .string(timing)].merging(points.map { ["points": .list($0)] } ?? [:]) { $1 })
        }
        func row(_ motion: [UInt8]) -> [UInt8] {
            [NodeKind.media.rawValue, 2, 0, 0, 0, 0xff, 0x3f] + motion
                + [UInt8(PropKey.image.rawValue & 255), UInt8(PropKey.image.rawValue >> 8)] + LoomRustPacket(.string("clip")).bytes.dropFirst(4)
        }
        func decode(_ bytes: [UInt8]) -> Style? {
            var reader = LoomRustReader(bytes), style = Style()
            return reader.readLeaf(into: &style).map { _ in style }
        }
        func count(_ n: Int) -> [UInt8] { (0..<4).map { UInt8(truncatingIfNeeded: n >> ($0 * 8)) } }
        func double(_ value: Double) -> [UInt8] { (0..<8).map { UInt8(truncatingIfNeeded: value.bitPattern >> ($0 * 8)) } }
        func track(_ kind: UInt8, _ rows: [[Double]]) -> [UInt8] {
            [kind] + [10, 0.4, 0, 1, -1].flatMap(double) + count(rows.count) + count(rows[0].count - 1) + rows.joined().flatMap(double)
        }
        func fields(_ list: [(String, [UInt8])]) -> [UInt8] {
            let entries = list.flatMap { key, bytes in count(key.utf8.count) + Array(key.utf8) + bytes }
            return [7] + count(list.count) + entries
        }
        func packed(_ value: Value) -> [UInt8] { Array(LoomRustPacket(value).bytes.dropFirst(4)) }
        let points: [Value] = [3, 1000, 500, 0.5].map(Value.double)
        let easeOut = [UInt8(3)] + double(0.4) + double(0.1)
        let spring = [UInt8(7)] + [0.4, 0.1, 3, 1000, 500, 0.5].flatMap(double)
        var motion = [UInt8(0xbf)] + count(3)
        motion += track(6, [[0, 0.5], [1, 1]])
        motion += track(11, [[0, -7, 12], [1, 0, 0]])
        motion += track(9, [[0, 0], [1, 1]])
        motion += double(0.3) + [7, 0, 0, 0, 0, 0, 0, 0, 9, 0, 0, 0, 0, 0, 0, 0]
        let whole = row(motion + easeOut + spring)
        let style = try XCTUnwrap(decode(whole)), read = try XCTUnwrap(style.hostedMotion?.v)
        XCTAssertEqual(style.image, "clip")
        XCTAssertEqual([read.move, read.glide], [LoomCurve(kind: .timing("easeOut"), duration: 0.4, delay: 0.1), LoomCurve(kind: .spring(mass: 3, stiffness: 1000, damping: 500, springDuration: 0.5), duration: 0.4, delay: 0.1)])
        for (flipped, y) in [(true, 12.0), (false, -12)] {
            let enter = read.tracks(size: size, anchor: .zero, flipped: flipped, from: .identity, opacity: 0.4) { CGPoint(x: 80, y: 30) }
            XCTAssertEqual(enter.map(\.key), ["loom.appear", "loom.appearSlide", "loom.appearOpacity"])
            XCTAssertEqual(enter.map(\.track.values), [
                [.transform(LoomNativeMotion.scaledTransform(0.5, size: size, anchor: .zero, pivot: CGPoint(x: 80, y: 30))), .transform(.identity)],
                [.point(CGPoint(x: -7, y: y)), .point(.zero)], [.number(0), .number(0.4)],
            ])
            XCTAssertEqual(enter.map(\.track.isAdditive), [false, true, false])
            XCTAssertEqual(enter.map(\.track.duration), [0.4, 0.4, 0.4])
        }
        XCTAssertEqual(read.level, 0.3)
        XCTAssertEqual(read.exit, [7, 9])
        XCTAssertTrue(read.tracks(leaves: true, size: size, anchor: .zero, flipped: true, from: .identity, opacity: 1).isEmpty)
        XCTAssertNil(try XCTUnwrap(decode(row([0x90] + easeOut))).hostedMotion?.v.exit)
        for broken in [[0xc0], [0x81, 0], [0x81] + count(1), [0x81] + count(1 << 30), [0x82] + double(1),
                       [0x84, 1], [0x90, 0] + double(1) + double(0), [0x90, 6], [0xa0, 7], [0x90, 8] + spring.dropFirst()] as [[UInt8]] {
            XCTAssertNil(decode(row(broken)))
        }
        for end in whole.indices {
            XCTAssertNil(decode(Array(whole[..<end])), "\(end)")
        }
        for (name, value) in [("enters", count(0)), ("enter", [0]), ("enter", count(1)), ("enter", count(1 << 30)), ("level", [3]), ("exit", [1]), ("growsFromPivot", [1])]
            + [("move", .record(["timing": .double(1)])), ("move", curve("spring", Array(points.dropLast()))), ("move", curve("spring")), ("move", curve("bezier")), ("move", curve("swing")),
               ("move", .record(["duration": .double(0.4)])), ("glide", .double(1))].map({ (name: String, value: Value) in (name, packed(value)) }) {
            XCTAssertNil(decode(row(fields([(name, value)]))), "\(name) \(value)")
        }
    }
}

import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class KeyframeGeometryTests: LoomUITestCase {
    private func makeView(_ source: String, native: Bool = false) throws -> LoomMacPageView {
        let view = try openPage(source, width: 400, height: 400, trust: .app)
        if native { view.media = { _, _ in EmptyControl(followsMotion: true) } }
        return shown(view)
    }

    private func chain(_ id: String, in view: LoomMacPageView) -> [CALayer] {
        view.attachmentLayers(id: id).first.map { Array(sequence(first: $0, next: \.superlayer)) } ?? []
    }

    private func inside(_ layer: CALayer) -> [CALayer] { (layer.sublayers ?? []).flatMap { [$0] + inside($0) } }

    private func corners(of layer: CALayer, _ rect: CGRect? = nil, in view: LoomMacPageView) -> [CGPoint] {
        let b = rect ?? layer.bounds
        return [CGPoint(x: b.minX, y: b.minY), CGPoint(x: b.maxX, y: b.minY), CGPoint(x: b.minX, y: b.maxY), CGPoint(x: b.maxX, y: b.maxY)].map { view.layer!.convert($0, from: layer) }
    }

    private func moment<T>(_ progress: Double, of layers: [CALayer], _ body: () throws -> T) throws -> T {
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        let kept = layers.map { ($0, $0.transform, $0.position, $0.bounds) }
        defer { for (layer, transform, position, bounds) in kept { (layer.transform, layer.position, layer.bounds) = (transform, position, bounds) } }
        for layer in layers {
            for a in (layer.animationKeys() ?? []).compactMap({ layer.animation(forKey: $0) as? CAKeyframeAnimation }) {
                guard let path = a.keyPath, ["transform", "position", "bounds"].contains(path), let times = a.keyTimes?.map(\.doubleValue), let values = a.values as? [NSValue] else { continue }
                let next = max(1, try XCTUnwrap(times.firstIndex { $0 >= progress })), by = CGFloat((progress - times[next - 1]) / (times[next] - times[next - 1]))
                func mixed<V>(_ value: (NSValue) -> V) -> V {
                    var (a, b) = (value(values[next - 1]), value(values[next]))
                    withUnsafeMutableBytes(of: &a) { a in withUnsafeBytes(of: &b) { b in
                        let (a, b) = (a.bindMemory(to: CGFloat.self), b.bindMemory(to: CGFloat.self))
                        for i in a.indices { a[i] += (b[i] - a[i]) * by }
                    } }
                    return a
                }
                switch path {
                case "transform": layer.transform = mixed(\.caTransform3DValue)
                case "position": layer.position = mixed(\.pointValue)
                default: layer.bounds = mixed(\.rectValue)
                }
            }
        }
        return try body()
    }

    func testMatrixKeyframesRunOnTheLayerWithTheirOffsetFoldedAfterTheProjection() throws {
        let view = try makeView("""
        state go = false
        Rect().fill(.accent).frame(width: 100, height: 60)
            .keyframes(matrix: go ? [[1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, -0.002, 0, 0, 0, 1], [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]] : [], x: go ? [20, 0] : [], y: go ? [10, 0] : [], duration: 0.5).id("card")
        """)
        view.runtime.set("go", .bool(true))
        view.updateNow()
        let layer = try XCTUnwrap(chain("card", in: view).first { $0.animation(forKey: "loom.kf.matrix") != nil })
        let a = try XCTUnwrap(layer.animation(forKey: "loom.kf.matrix") as? CAKeyframeAnimation)
        XCTAssertEqual(a.keyPath, "transform")
        let first = try XCTUnwrap((a.values?.first as? NSValue)?.caTransform3DValue)
        XCTAssertEqual(first.m41, 20, accuracy: 1e-9)
        XCTAssertEqual(first.m42, 10, accuracy: 1e-9)
        XCTAssertNil(layer.animation(forKey: "loom.kf.x"))
        XCTAssertNil(layer.animation(forKey: "loom.kf.y"))
        view.runtime.set("go", .bool(false))
        view.updateNow()
        XCTAssertNil(layer.animation(forKey: "loom.kf.matrix"))
    }

    func testMaskRectClipsWhatTheViewShowsAfterItsMatrix() throws {
        let view = try makeView("""
        state go = false
        ZStack {
        Rect().fill(.accent).frame(width: 100, height: 60)
            .keyframes(matrix: go ? [[1, 0, 0, 0, 0, 0.7071, 0.7071, -0.0014, 0, -0.7071, 0.7071, 0, 0, 0, 0, 1], [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]] : [],
                       maskRect: go ? [[-1000, 30, 2000, 1000], [-1000, -1000, 2000, 2000]] : [], duration: 0.5).id("card")
        }.frame(width: 400, height: 400)
        """)
        view.runtime.set("go", .bool(true))
        view.updateNow()
        let layers = chain("card", in: view) + inside(try XCTUnwrap(view.attachmentLayers(id: "card").first))
        let window = try XCTUnwrap(layers.first { $0.animation(forKey: "loom.clip.bounds") != nil })
        let card = try XCTUnwrap(view.pageRect("card", skipHidden: false, layoutOnly: true))
        let shown = { try self.moment($0, of: layers) { self.corners(of: window, window.bounds.intersection(card.insetBy(dx: -100, dy: -100)), in: view) }.map { $0.y - card.minY } }
        let first = try shown(0)
        XCTAssertTrue(first.allSatisfy { $0 >= 30 - 1e-6 }, "\(first)")
        XCTAssertTrue(first.contains { abs($0 - 30) < 1e-6 })
        XCTAssertTrue(first.contains { $0 > 40 })
        XCTAssertEqual(try XCTUnwrap(shown(1).min()), -100, accuracy: 0.01)
        view.runtime.set("go", .bool(false))
        view.updateNow()
        XCTAssertNil(window.animation(forKey: "loom.clip.bounds"))
    }

    func testMatrixAndMaskKeyframesOnAMediaReachItsHostedView() throws {
        let view = try makeView("""
        state go = false
        VStack {
            Media("card").frame(width: 100, height: 60)
                .keyframes(matrix: go ? [[0.8, 0, 0, 0, 0, 0.6, 0.8, -0.002, 0, -0.8, 0.6, 0, 15, 25, 0, 1], [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]] : [],
                           maskRect: go ? [[-1000, 30, 2000, 1000], [-1000, -1000, 2000, 2000]] : [], duration: 0.5).id("card")
        }.frame(width: 400, height: 400)
        """, native: true)
        view.runtime.set("go", .bool(true))
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "card"))
        let native = try XCTUnwrap(view.nativeView(id: element.style.id)), layer = try XCTUnwrap(native.layer), mask = try XCTUnwrap(layer.mask)
        let drawn = chain("card", in: view), source = try XCTUnwrap(drawn.first)
        let mirror = try XCTUnwrap(layer.animation(forKey: "loom.slot.transform") as? CAKeyframeAnimation)
        let matrix = try XCTUnwrap(drawn.compactMap { $0.animation(forKey: "loom.kf.matrix") }.first)
        XCTAssertEqual([mirror.beginTime, mirror.duration], [matrix.beginTime, matrix.duration])
        let root = try XCTUnwrap(view.layer), card = try XCTUnwrap(view.pageRect(element.style.id, skipHidden: false, layoutOnly: true))
        for progress in [0, 0.1, 0.35, 0.8, 1] {
            let (fromNative, fromSource) = try moment(progress, of: drawn + [layer]) { (corners(of: layer, in: view), corners(of: source, card, in: view)) }
            for (a, b) in zip(fromNative.sorted { ($0.y, $0.x) < ($1.y, $1.x) }, fromSource.sorted { ($0.y, $0.x) < ($1.y, $1.x) }) {
                XCTAssertEqual(a.x, b.x, accuracy: 0.01)
                XCTAssertEqual(a.y, b.y, accuracy: 0.01)
            }
        }
        let windows = try XCTUnwrap((mask.animation(forKey: "loom.slot.path") as? CAKeyframeAnimation)?.values)
        let times = try XCTUnwrap((mask.animation(forKey: "loom.slot.path") as? CAKeyframeAnimation)?.keyTimes).map(\.doubleValue)
        for index in 0..<3 {
            let edge = try moment(times[index], of: [layer]) {
                var points: [CGPoint] = []
                (windows[index] as! CGPath).applyWithBlock { element in
                    if element.pointee.type != .closeSubpath { points.append(root.convert(element.pointee.points[0], from: layer)) }
                }
                return points.map { $0.y - card.minY }.min()
            }
            XCTAssertEqual(try XCTUnwrap(edge), 30 - 1030 * times[index], accuracy: 0.01)
        }
        view.runtime.set("go", .bool(false))
        view.updateNow()
        XCTAssertNil(layer.animation(forKey: "loom.slot.transform"))
        XCTAssertNil(layer.mask)
    }

    func testADocumentMatrixKeepsAllSixteenValuesInCoreAnimation() throws {
        let values: [Double] = [
            0.875, -0.125, 0.25, 0.0008197126159111037,
            -0.375, 0.9375, -0.0625, -5.019292156481184e-20,
            0.1875, -0.3125, 0.75, -0.0015754598276630867,
            22.625, -13.375, 3.5, 1.0,
        ]
        let view = try openPage("state matrix = []\nRect().frame(width: 10, height: 10)", width: 10, height: 10, state: ["matrix": .list(values.map(Value.double))], trust: .app)
        let matrix = try XCTUnwrap(view.runtime.value(of: "matrix").flatMap { CATransform3D(loom: $0) })
        XCTAssertEqual(
            [matrix.m11, matrix.m12, matrix.m13, matrix.m14, matrix.m21, matrix.m22, matrix.m23, matrix.m24,
             matrix.m31, matrix.m32, matrix.m33, matrix.m34, matrix.m41, matrix.m42, matrix.m43, matrix.m44],
            values.map { CGFloat($0) }
        )
    }
}

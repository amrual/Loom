import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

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

final class SurfaceTests: VisibleWindowTestCase {
    func render(_ source: String, trust: LoomTrust = .app) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 300, trust: trust, encoded: true)
        keepWindow(view, style: [.titled])
        view.updateNow()
        return view
    }

    func testParticlesBuildAnEmitterAndStayWithinUntrustedLimits() throws {
        let view = try render("""
        ZStack { Rect().frame(width: 100, height: 100).particles(birthRate: 1000, lifetime: 5, velocity: 30, color: "red", shape: "circle", y: 1, cells: [["birthRate": 1000, "lifetime": 5], ["birthRate": 10, "image": "star"]]).id("fx") }
        """, trust: .untrusted)
        let l = try layer(view, "fx")
        let emitter = try XCTUnwrap(l.surface?.emitter)
        XCTAssertEqual(emitter.emitterShape, .circle)
        XCTAssertEqual(emitter.emitterPosition, CGPoint(x: 50, y: 100))
        let cells = try XCTUnwrap(emitter.emitterCells)
        XCTAssertEqual(cells.count, 2)
        let live = cells.reduce(Float(0)) { $0 + $1.birthRate * $1.lifetime }
        XCTAssertLessThanOrEqual(live, LoomLimits.of(.untrusted).particles + 0.5)
        XCTAssertNotNil(cells[0].contents)
        XCTAssertEqual(cells[0].color, LoomTheme.light.colors["red"])
    }

    func testParticleEmittersPauseWhileTheWindowIsInTheBackground() throws {
        let view = try render("""
        ZStack { Rect().frame(width: 100, height: 100).particles(birthRate: 20, lifetime: 2, velocity: 30).id("fx") }
        """)
        let emitter = try XCTUnwrap(try layer(view, "fx").surface?.emitter)
        XCTAssertTrue(view.freezesWindowParticles, "a window that can become key but is not key is in the background")
        XCTAssertEqual(emitter.speed, 0)
        view.renderer.dustFrozen = false
        XCTAssertEqual(emitter.speed, 1)
        view.renderer.dustFrozen = true
        XCTAssertEqual(emitter.speed, 0)
    }

    func testParticlesNodeUsesCoreAnimationByDefaultAndReleasesAMissingFile() throws {
        let view = try render("""
        state sprite = false
        VStack {
            Particles(birthRate: 20).frame(width: 80, height: 80).id("ca")
            Particles(birthRate: 20, engine: "spritekit").frame(width: 80, height: 80)
            if sprite { Particles("missing.sks").frame(width: 80, height: 80).id("sk") }
        }
        """)
        let particle = try XCTUnwrap(view.attachmentLayers(id: "ca").first)
        XCTAssertTrue(particle.isDescendant(of: try XCTUnwrap(view.layer)))
        XCTAssertFalse(particle.bounds.isEmpty)
        XCTAssertTrue(view.subviews.isEmpty)
        set(view, "sprite", .bool(true))
        XCTAssertNil(try layer(view, "sk").surface?.emitter)
        let sprite = try XCTUnwrap(view.attachmentLayer(id: "sk"))
        XCTAssertEqual(sprite.frame.size, CGSize(width: 80, height: 80))
        XCTAssertNil(sprite.contents, "a file that is not in the bundle shows nothing")
        set(view, "sprite", .bool(false))
        XCTAssertTrue(view.attachmentLayers(id: "sk").isEmpty, "hidden emitters are released")
        XCTAssertNil(sprite.superlayer)
    }

    func testScene3DSetsItsPerspective() throws {
        let view = try render("""
        Scene3D(perspective: 400) { Rect().frame(width: 50, height: 50).fill("red").rotation3D(40, axis: "y", perspective: 0).id("card") }.frame(width: 100, height: 100).id("scene")
        """)
        let scene = try XCTUnwrap(view.attachmentLayers(id: "scene").first)
        XCTAssertEqual(scene.sublayerTransform.m34, -1.0 / 400, accuracy: 1e-9)
    }

    func testTransformMatrixAnchorBlendAndBackdrop() throws {
        let view = try render("""
        ZStack {
            Rect().frame(width: 40, height: 20).fill("red").transform(matrix: [1, 0, 0, 1, 10, 5]).anchor(x: 0, y: 0).id("m")
            Rect().frame(width: 40, height: 20).fill("blue").anchor(.trailing).blend("multiply").id("b")
            Rect().frame(width: 40, height: 20).backdrop(blur: 500, saturation: 1.8).id("g")
        }
        """, trust: .untrusted)
        let m = try XCTUnwrap(view.attachmentLayers(id: "m").first)
        XCTAssertEqual(m.anchorPoint, .zero)
        XCTAssertEqual(m.transform.m41, 10)
        XCTAssertEqual(m.transform.m42, 5)
        XCTAssertEqual(m.frame.size, CGSize(width: 40, height: 20))
        let b = try XCTUnwrap(view.attachmentLayers(id: "b").first)
        XCTAssertEqual(b.anchorPoint, CGPoint(x: 1, y: 0.5))
        let g = try XCTUnwrap(view.attachmentLayers(id: "g").first)
        XCTAssertEqual(b.frame, g.frame, "anchors don't move the frame")
        XCTAssertNotNil(b.compositingFilter)
        let filters = try XCTUnwrap(g.backgroundFilters as? [CIFilter])
        XCTAssertEqual(filters.count, 2)
        XCTAssertEqual(filters[0].value(forKey: kCIInputRadiusKey) as? CGFloat, LoomLimits.of(.untrusted).blur)
    }

    func testAdditiveBlendUpdatesAndClearsOnTheSameLayer() throws {
        let view = try render("""
        state mode = "plusL"
        Rect().frame(width: 40, height: 20).fill("blue").blend(mode).id("light")
        """)
        let light = try XCTUnwrap(view.attachmentLayers(id: "light").first)
        XCTAssertEqual(light.compositingFilter as? String, "plusL")
        set(view, "mode", .string("linearDodge"))
        XCTAssertEqual((light.compositingFilter as? CIFilter)?.name, "CILinearDodgeBlendMode")
        set(view, "mode", .string(""))
        XCTAssertNil(light.compositingFilter)
    }

    func testPlusLMatchesCoreAnimationPixels() throws {
        guard #available(macOS 10.15, *) else { throw XCTSkip("Metal readback requires macOS 10.15") }
        let view = try render("""
        ZStack {
            Rect().fill("#267FA0").frame(width: 120, height: 80)
            Circle().fill("#FF9944").opacity(0.45).frame(width: 40, height: 40).blend("plusL").id("light")
        }
        """)
        let blend = try XCTUnwrap(try XCTUnwrap(view.attachmentLayers(id: "light").first).compositingFilter)
        for scale in [1, 2] {
            let size = CGSize(width: 120, height: 80)
            let probe = try SurfacePixelProbe(size: size, scale: scale)
            let base = CALayer()
            base.anchorPoint = .zero
            base.bounds.size = size
            base.backgroundColor = NSColor(srgbRed: 0.12, green: 0.48, blue: 0.65, alpha: 0.8).cgColor
            let light = CALayer()
            light.frame = CGRect(x: 10, y: 10, width: 70, height: 60)
            light.cornerRadius = 7
            light.backgroundColor = NSColor(srgbRed: 0.80, green: 0.46, blue: 0.21, alpha: 0.42).cgColor
            probe.root.addSublayer(base)
            base.addSublayer(light)
            LoomLayerTransaction.begin(animated: false)
            light.compositingFilter = "plusL"
            LoomLayerTransaction.commit()
            let reference = try probe.pixels()
            XCTAssertGreaterThan(Set(reference).count, 6)
            LoomLayerTransaction.begin(animated: false)
            light.compositingFilter = nil
            LoomLayerTransaction.commit()
            XCTAssertFalse(try probe.pixels() == reference)
            LoomLayerTransaction.begin(animated: false)
            light.compositingFilter = blend
            LoomLayerTransaction.commit()
            XCTAssertTrue(try probe.pixels() == reference)
        }
    }

    func testCoreAnimationBlendsReachTheBackdropThroughALayeredContainer() throws {
        guard #available(macOS 10.15, *) else { throw XCTSkip("Metal readback requires macOS 10.15") }
        let source = """
        state screen = "screenBlendMode"
        ZStack(alignment: .topLeading) {
            Rect().fill("#0F87FF").frame(width: 40, height: 40)
            ZStack(alignment: .topLeading) {
                Rect().fill("#FFFFFF00").frame(width: 40, height: 40).blend(screen).id("screen")
                ZStack(alignment: .topLeading) { Rect().fill("#FFFFFF66").frame(width: 40, height: 40) }.frame(width: 40, height: 40)
                    .mask { Rect().fill("#FFFFFF").frame(width: 40, height: 40) }.blend("plusL").id("light")
            }.frame(width: 40, height: 40).offset(x: 0.25, y: 0).id("wrapper")
        }.frame(width: 40, height: 40)
        """
        let document = try LoomCompiler.compile(source, trust: .app)
        let size = CGSize(width: 40, height: 40)
        let view = openPage(document: document, frame: CGRect(origin: .zero, size: size), trust: .app, rendersInitially: false)
        let probe = try SurfacePixelProbe(size: size, scale: 1)
        probe.root.addSublayer(try XCTUnwrap(view.layer))
        view.updateNow()
        XCTAssertEqual(try XCTUnwrap(view.attachmentLayers(id: "screen").first).compositingFilter as? String, "screenBlendMode")
        XCTAssertEqual(try XCTUnwrap(view.attachmentLayers(id: "light").first).superlayer, try XCTUnwrap(view.attachmentLayers(id: "wrapper").first))
        let i = (20 * 40 + 20) * 4
        var pixels = try probe.pixels()
        XCTAssertEqual([pixels[i + 2], pixels[i + 1], pixels[i]], [117, 237, 255])
        set(view, "screen", .string("screen"))
        pixels = try probe.pixels()
        XCTAssertEqual([pixels[i + 2], pixels[i + 1], pixels[i]], [111, 183, 255])
    }

    func testPathStrokeDashCapsAndMorph() throws {
        let view = try render("""
        state t = false
        Path(t ? "M0 0 L10 10 L20 0" : "M0 0 L10 0 L20 0").frame(width: 40, height: 40).border("blue", 2).stroke(start: 0, end: t ? 1 : 0.5).dash([4, 2]).lineCap("round").lineJoin("bevel").fillRule("evenOdd").animation(0.3).id("p")
        """)
        let shape = try XCTUnwrap(view.attachmentLayers(id: "p").flatMap { [$0] + ($0.sublayers ?? []) }.compactMap { $0 as? CAShapeLayer }.first)
        XCTAssertEqual(shape.strokeEnd, 0.5)
        XCTAssertEqual(shape.lineDashPattern, [4, 2])
        XCTAssertEqual(shape.lineCap, .round)
        XCTAssertEqual(shape.lineJoin, .bevel)
        XCTAssertEqual(shape.fillRule, .evenOdd)
        set(view, "t", .bool(true))
        XCTAssertNotNil(shape.animation(forKey: "path"), "paths with the same commands morph")
        XCTAssertNotNil(shape.animation(forKey: "strokeEnd"))
        XCTAssertEqual(shape.strokeEnd, 1)
    }

    func testTextRevealKeepsMultilineMaskBandsWhenPlayedInReverse() throws {
        let phrase = "A quiet dawn\nThe train leaves"
        let count = (phrase as NSString).length
        let view = try render("""
        state reverse = false
        on flip() { reverse = !reverse }
        Text("A quiet dawn\\nThe train leaves").lineLimit(0).frame(width: 180).id("reveal")
            .keyframes(reveal: reverse ? [\(count), 0] : [0, \(count)], duration: 2)
        """)
        let text = try XCTUnwrap(view.attachmentLayers(id: "reveal").flatMap { [$0] + ($0.sublayers ?? []) }.first { $0.mask != nil })
        let box = view.text.box(try XCTUnwrap(view.element(id: "reveal")), maxWidth: text.bounds.width)
        XCTAssertEqual(box.lines.count, 2)
        func installedPaths() throws -> [CGPath] {
            let mask = try XCTUnwrap(text.mask as? CAShapeLayer)
            let animation = try XCTUnwrap(mask.animation(forKey: "loom.kf.reveal") as? CAKeyframeAnimation)
            XCTAssertEqual(animation.calculationMode, .discrete)
            return try XCTUnwrap(animation.values as? [CGPath])
        }

        let forward = try installedPaths()
        XCTAssertEqual(forward.count, count + 1)
        let first = try XCTUnwrap(forward.first)
        let last = try XCTUnwrap(forward.last)
        XCTAssertTrue(first.isEmpty)
        XCTAssertEqual(last.boundingBoxOfPath, text.bounds)
        XCTAssertEqual((text.mask as? CAShapeLayer)?.path, last)
        let boundary = NSMaxRange(box.lineRange(0))
        let completeFirstLine = forward[boundary].boundingBoxOfPath
        XCTAssertEqual(completeFirstLine.width, text.bounds.width)
        XCTAssertLessThan(completeFirstLine.height, text.bounds.height)
        XCTAssertFalse(forward[boundary].contains(CGPoint(x: 2, y: completeFirstLine.maxY + 1)))
        XCTAssertTrue(forward[boundary + 1].contains(CGPoint(x: 2, y: completeFirstLine.maxY + 1)))
        XCTAssertFalse(forward[boundary + 1].contains(CGPoint(x: 170, y: completeFirstLine.maxY + 1)))

        XCTAssertTrue(view.handle("flip"))
        XCTAssertEqual(Array(try installedPaths().reversed()), forward)
        XCTAssertEqual((text.mask as? CAShapeLayer)?.path, first)
    }

    func testTimingAndScrubDriveTheLayerClock() throws {
        let view = try render("""
        state p = 0.25
        VStack {
            Rect().fill("accent").frame(width: 20, height: 20).speed(0.5).timeOffset(0.2).id("s")
            Rect().fill("accent").frame(width: 20, height: 20).keyframes(opacity: [0, 1], duration: 2).scrub(by: p).id("k")
        }
        """)
        let s = try XCTUnwrap(view.attachmentLayers(id: "s").first)
        XCTAssertEqual(s.speed, 0.5)
        XCTAssertEqual(s.timeOffset, 0.2, accuracy: 1e-6)
        let k = try XCTUnwrap(view.attachmentLayers(id: "k").first)
        XCTAssertEqual(k.speed, 0)
        XCTAssertEqual(k.timeOffset, 0.5, accuracy: 1e-6)
        let a = try XCTUnwrap(k.animation(forKey: "opacity"))
        XCTAssertFalse(a.isRemovedOnCompletion)
        set(view, "p", .double(1))
        XCTAssertEqual(k.timeOffset, 2, accuracy: 1e-6)
    }


    func testRowsScrolledAwayLeaveTheInactivePauseSet() throws {
        let view = try render("""
        ScrollView {
            List(spacing: 0) {
                for i in range(200) {
                    ZStack(alignment: .topLeading) {
                        Circle().fill("accent").frame(width: 10, height: 10).keyframes(scale: [1, 0.5], duration: 1, repeat: true).id("d\\(i)")
                    }.frame(height: 40).fillWidth().id("r\\(i)")
                }
            }
        }
        """)
        view.pausesWhenInactive = true
        let first = try XCTUnwrap(view.attachmentLayers(id: "d0").first)
        XCTAssertEqual(first.speed, 0)
        XCTAssertTrue(view.renderer.pausedLayers.contains(first))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 150 * 40)
        XCTAssertNil(view.attachmentLayer(id: "d0"))
        let realized = (0..<200).compactMap { view.attachmentLayer(id: "d\($0)") }
        XCTAssertFalse(realized.isEmpty)
        XCTAssertTrue(realized.allSatisfy { $0.speed == 0 && view.renderer.pausedLayers.contains($0) })
        XCTAssertEqual(view.renderer.pausedLayers.allObjects.count, realized.count)
        view.pausesWhenInactive = false
        XCTAssertTrue(realized.allSatisfy { $0.speed == 1 })
    }

    func testNestedRowsInsertedWhileInactiveArePausedOnceAndResume() throws {
        let view = try render("""
        state rows = [0, 1]
        VStack(spacing: 0) {
            for i in rows key i {
                ZStack {
                    HStack(spacing: 0) {
                        Circle().fill("accent").frame(width: 10, height: 10).keyframes(scale: [1, 0.5], duration: 1, repeat: true).id("d\\(i)")
                        Rect().fill("accent").frame(width: 10, height: 10).id("s\\(i)")
                    }
                }.frame(height: 20).fillWidth().id("r\\(i)")
            }
        }
        """)
        view.pausesWhenInactive = true
        XCTAssertEqual(view.renderer.pausedLayers.allObjects.count, 2)
        set(view, "rows", .list([0, 1, 2, 3].map { Value.int($0) }))
        let dots = try (0..<4).map { try XCTUnwrap(view.attachmentLayers(id: "d\($0)").first) }
        XCTAssertTrue(dots.allSatisfy { $0.speed == 0 && view.renderer.pausedLayers.contains($0) })
        XCTAssertEqual(view.renderer.pausedLayers.allObjects.count, 4)
        XCTAssertEqual(try XCTUnwrap(view.attachmentLayers(id: "s3").first).speed, 1)
        view.pausesWhenInactive = false
        XCTAssertTrue(dots.allSatisfy { $0.speed == 1 })
        XCTAssertTrue(view.renderer.pausedLayers.allObjects.isEmpty)
    }

    func testTransitionsDoNotStallOnLayersPausedWhileInactive() throws {
        let view = try rendered("""
        state shown = false
        ZStack {
            if shown {
                Circle().fill("accent").frame(width: 10, height: 10).keyframes(scale: [1, 0.5], duration: 1, repeat: true).transition("fade").animation(duration: 0.3, curve: "easeOut").id("d")
            }
        }
        """, width: 300, height: 300, trust: .app, encoded: true)
        view.pausesWhenInactive = true
        keepWindow(view, style: [.titled])
        set(view, "shown", .bool(true))
        let dot = try XCTUnwrap(view.attachmentLayers(id: "d").first)
        XCTAssertEqual(dot.speed, 0)
        XCTAssertTrue(dot.animationNames.contains(where: dot.repeatsForever))
        XCTAssertNil(dot.animation(forKey: "appear"))
        set(view, "shown", .bool(false))
        XCTAssertNil(dot.animation(forKey: "retire"))
    }

    func testALeavingLayerGoesWhenAnInactiveWindowPausesItsParent() throws {
        let view = try render("""
        state shown = true
        ZStack {
            if shown { Circle().fill("accent").frame(width: 10, height: 10).transition("slideRight|slideLeft").animation(duration: 60, curve: "easeOut").id("d") }
        }.frame(width: 40, height: 40).keyframes(scale: [1, 0.5], duration: 1, repeat: true)
        """)
        let dot = try XCTUnwrap(view.attachmentLayers(id: "d").first)
        set(view, "shown", .bool(false))
        XCTAssertNotNil(dot.superlayer)
        view.pausesWhenInactive = true
        XCTAssertNil(dot.superlayer)
    }

    func testUntrustedKeyframesAreCapped() throws {
        let view = try render("""
        Rect().frame(width: 20, height: 20).keyframes(opacity: [0, 1], duration: 1000, repeat: true).id("k")
        """, trust: .untrusted)
        let a = try XCTUnwrap(try XCTUnwrap(view.attachmentLayers(id: "k").first).animation(forKey: "opacity"))
        XCTAssertEqual(a.duration, LoomLimits.of(.untrusted).duration)
        XCTAssertEqual(a.repeatCount, LoomLimits.of(.untrusted).repeats)
    }

    func testTrustSetAfterTheFirstRenderLiftsTheLimits() throws {
        let view = try render("""
        VStack { Rect().frame(width: 20, height: 20).keyframes(opacity: [0, 1], duration: 1, repeat: true).id("k") }
        """, trust: .untrusted)
        XCTAssertEqual(try XCTUnwrap(view.attachmentLayers(id: "k").first).animation(forKey: "opacity")?.repeatCount, LoomLimits.of(.untrusted).repeats)
        view.session.trust = .app
        view.needsLayout = true
        view.updateNow()
        XCTAssertEqual(try XCTUnwrap(view.attachmentLayers(id: "k").first).animation(forKey: "opacity")?.repeatCount, .infinity)
    }

    func testSubtreeMask() throws {
        let view = try render("""
        state wide = false
        VStack { Rect().frame(width: 100, height: 60).fill("red").mask { Circle().frame(width: wide ? 60 : 30, height: wide ? 60 : 30).id("hole") }.id("masked") }
        """)
        let hole = try XCTUnwrap(view.attachmentLayers(id: "hole").first)
        let wrapper = try XCTUnwrap(view.attachmentLayers(id: "masked").first)
        let mask = try XCTUnwrap(wrapper.mask)
        XCTAssertTrue(hole.superlayer?.superlayer === mask)
        XCTAssertEqual(mask.frame, wrapper.bounds)
        XCTAssertEqual(wrapper.bounds.size, CGSize(width: 100, height: 60))
        set(view, "wide", .bool(true))
        XCTAssertEqual(hole.bounds.size, CGSize(width: 60, height: 60))
    }

    func testSurfaceStaysRareRoundTripsAndResetsOnRecycle() throws {
        let doc = try LoomCompiler.compile("""
        VStack { Rect().particles(birthRate: 3).replicate(count: 2).transform(matrix: [1, 0, 0, 1, 0, 0]).anchor(x: 0, y: 1).blend("screen").backdrop(blur: 3).stroke(end: 0.5).dash([1]).lineCap("round").lineJoin("round").fillRule("evenOdd").speed(2).timeOffset(1).beginTime(0.5).scrub(0.3); Scene3D { Text("a") }; Particles("fire.sks"); Text("plain") }
        """)
        XCTAssertEqual(try Document(data: doc.encoded()), doc)
        let rt = LoomTestPage(document: doc)
        var rect: Element?
        var plain: Element?
        rt.root.forEachDescendant { if $0.kind == .rect { rect = $0 } else if $0.kind == .text, $0.style.text == "plain" { plain = $0 } }
        XCTAssertTrue(rect?.style.hasSurface ?? false)
        XCTAssertFalse(plain?.style.hasSurface ?? true)
        XCTAssertLessThanOrEqual(class_getInstanceSize(Element.self), 600)
    }

    func testLayersFromThePoolCarryNoSurface() throws {
        let view = try render("""
        state on = true
        VStack { if on { ZStack { Rect().frame(width: 4, height: 4) }.frame(width: 40, height: 40).replicate(3).anchor(x: 0, y: 0).blend("screen").speed(2).particles(birthRate: 1).id("a") } }
        """)
        let a = try layer(view, "a")
        set(view, "on", .bool(false))
        XCTAssertNil(a.surface)
        XCTAssertEqual(a.anchorPoint, CGPoint(x: 0.5, y: 0.5))
        XCTAssertNil(a.compositingFilter)
        XCTAssertEqual(a.speed, 1)
        XCTAssertTrue(a.sublayers?.isEmpty ?? true)
    }

    func testTextRevealKeepsEarlierPathsIndependentOfLaterLines() throws {
        let view = try render("""
        Text("First\\nSecond\\nThird\\nFinal line").lineLimit(0).frame(width: 180).id("copy")
            .keyframes(reveal: [0, 8], duration: 1)
        """)
        let text = try XCTUnwrap(view.attachmentLayers(id: "copy").first)
        XCTAssertTrue(([text] + (text.sublayers ?? [])).contains { $0.mask != nil })
        let box = view.text.box(try XCTUnwrap(view.element(id: "copy")), maxWidth: text.bounds.width)
        guard box.lines.count == 4 else { return XCTFail("Expected four lines") }
        let start = box.lineRange(3).location
        let origin = TextLayer.origin(box, bounds: text.bounds, inset: Insets(), align: box.key.align)
        let counts = [box.string.length, start, 1, start + 1, 0, start, -1]
        let paths = box.revealPaths(counts, origin: origin, bounds: text.bounds)
        for (index, count) in counts.enumerated() {
            XCTAssertEqual(paths[index], box.revealPaths([count], origin: origin, bounds: text.bounds)[0])
        }
        let prefix = paths[1].boundingBoxOfPath
        XCTAssertEqual(paths[0].boundingBoxOfPath, text.bounds)
        XCTAssertLessThan(prefix.height, text.bounds.height)
        XCTAssertTrue(paths[3].contains(CGPoint(x: 2, y: prefix.maxY + 1)))
        XCTAssertFalse(paths[3].contains(CGPoint(x: 170, y: prefix.maxY + 1)))
        XCTAssertTrue(paths[4].isEmpty)
        XCTAssertTrue(paths[6].isEmpty)
    }

    func testTextRevealShowsRightToLeftTextFromTheRight() throws {
        let view = try render("""
        Text("שלום עולם").frame(width: 180).id("copy")
            .keyframes(reveal: [0, 9], duration: 1)
        """)
        let text = try XCTUnwrap(view.attachmentLayers(id: "copy").first)
        XCTAssertTrue(([text] + (text.sublayers ?? [])).contains { $0.mask != nil })
        let box = view.text.box(try XCTUnwrap(view.element(id: "copy")), maxWidth: text.bounds.width)
        let origin = TextLayer.origin(box, bounds: text.bounds, inset: Insets(), align: box.key.align)
        let path = box.revealPaths([1], origin: origin, bounds: text.bounds)[0]
        let line = try XCTUnwrap(box.lines.first)
        func letter(_ index: Int) -> CGPoint {
            let middle = (CTLineGetOffsetForStringIndex(line, index, nil) + CTLineGetOffsetForStringIndex(line, index + 1, nil)) / 2
            return CGPoint(x: origin.x + box.origins[0].x + middle, y: text.bounds.midY)
        }
        XCTAssertTrue(path.contains(letter(0)))
        XCTAssertFalse(path.contains(letter(1)))
        XCTAssertFalse(path.contains(letter(8)))
    }

    func testDefaultGlassOfAScrolledPageInDayAndNight() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            Rect().fill(.background).frame(width: 360, height: 480)
            ScrollView {
                VStack(spacing: 4) {
                    for i in range(40) key i {
                        HStack(spacing: 8) {
                            Rect().fill(i % 3 == 0 ? "#2F7FE0" : i % 3 == 1 ? "#F2B705" : "#45A857").frame(width: 140, height: 24).cornerRadius(10)
                            Text("message \\(i)")
                            Spacer()
                        }.frame(width: 360, height: 28)
                    }
                }
            }.frame(width: 360, height: 480).id("chat")
            ZStack { Text("Chat") }.frame(width: 320, height: 44).glass(radius: 22).offset(x: 20, y: 12).id("bar")
            ZStack(alignment: .topLeading) {
                ZStack {}.frame(width: 44, height: 44).glass(radius: 22).id("left")
                ZStack {}.frame(width: 44, height: 44).glass(radius: 22).offset(x: 52).id("right")
            }.frame(width: 96, height: 44).glassGroup(spacing: 16).offset(x: 20, y: 420)
            ZStack { Text("Send") }.frame(width: 120, height: 44).glass(radius: 22, interactive: true).onTap {}.offset(x: 220, y: 420).id("send")
        }.frame(width: 360, height: 480)
        """
        let regions = [("bar", CGRect(x: 20, y: 12, width: 320, height: 44)), ("group", CGRect(x: 20, y: 420, width: 96, height: 44)),
                       ("button", CGRect(x: 220, y: 420, width: 120, height: 44))]
        var bars: [[Int]] = []
        try LoomPlatformView.withSoftwareSnapshot {
            for (name, theme) in [("day", LoomTheme.light), ("night", LoomTheme.dark)] {
                let view = try openPage(source, width: 360, height: 480, theme: theme, encoded: true)
                keepWindow(view)
                view.updateNow()
                view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 200, animated: false)
                view.updateNow()
                CATransaction.flush()
                for id in ["bar", "left", "right", "send"] {
                    let node = try layer(view, id)
                    XCTAssertNotNil(node.surface?.glass, "\(name) \(id)")
                }
                let image = try XCTUnwrap(view.snapshotImage(scale: 2), name)
                for (id, rect) in regions {
                    let part = try XCTUnwrap(image.cropping(to: rect.applying(CGAffineTransform(scaleX: 2, y: 2))))
                    let data = bytes(part)
                    XCTAssertFalse(data.isEmpty, id)
                    let means = (0..<3).map { channel in
                        let total = stride(from: channel, to: data.count, by: 4).reduce(0) { $0 + Int(data[$1]) }
                        return Int((Double(total * 10) / Double(part.width * part.height)).rounded())
                    }
                    if id == "bar" { bars.append(means) }
                }
            }
        }
        XCTAssertNotEqual(bars[0], bars[1])
    }
}

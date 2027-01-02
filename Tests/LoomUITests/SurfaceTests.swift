import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class SurfaceTests: LoomUITestCase {
    func render(_ source: String, trust: LoomTrust = .app, size: CGFloat = 300) throws -> LoomMacPageView {
        let view = try openPage(source, width: size, height: size, trust: trust, encoded: true)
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

    func testWallpaperTransitionIsLimitedToTheTrustDuration() throws {
        let view = try render("""
        state phase = 0
        ZStack { Rect().frame(width: 100, height: 100).gradient(colors: ["#7FA381", "#FFF5C5", "#336F55", "#FBE37D"], type: "wallpaper", phase: phase, duration: 60).id("paper") }
        """, trust: .untrusted)
        view.runtime.set("phase", .int(1))
        view.updateNow()
        let wallpaper = try XCTUnwrap(try layer(view, "paper").sublayers?.compactMap { $0 as? LoomWallpaperLayer }.first)
        XCTAssertEqual(try XCTUnwrap(wallpaper.animation(forKey: "contents")).duration, LoomLimits.of(.untrusted).duration)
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
        view.runtime.set("sprite", .bool(true))
        view.updateNow()
        XCTAssertNil(try layer(view, "sk").surface?.emitter)
        let sprite = try XCTUnwrap(view.attachmentLayer(id: "sk"))
        XCTAssertEqual(sprite.frame.size, CGSize(width: 80, height: 80))
        XCTAssertNil(sprite.contents, "a file that is not in the bundle shows nothing")
        view.runtime.set("sprite", .bool(false))
        view.updateNow()
        XCTAssertTrue(view.attachmentLayers(id: "sk").isEmpty, "hidden emitters are released")
        XCTAssertNil(sprite.superlayer)
    }

    func testHugeNumbersFromADocumentAreClamped() throws {
        let view = try render("""
        state many = pow(10, 30)
        VStack {
            ZStack { Circle().frame(width: 6, height: 6).fill("red") }.frame(width: 60, height: 60).replicate(count: many, rotation: 30).id("ring")
            Text("abc").keyframes(reveal: [0, many], duration: 1).id("text")
        }
        """, trust: .untrusted)
        view.runtime.set("many", .double(-1e30))
        view.updateNow()
    }

    func testScene3DSetsItsPerspective() throws {
        let view = try render("""
        Scene3D(perspective: 400) { Rect().frame(width: 50, height: 50).fill("red").rotation3D(40, axis: "y", perspective: 0).id("card") }.frame(width: 100, height: 100).id("scene")
        """)
        let scene = try layer(view, "scene")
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
        let m = try layer(view, "m")
        XCTAssertEqual(m.anchorPoint, .zero)
        XCTAssertEqual(m.transform.m41, 10)
        XCTAssertEqual(m.transform.m42, 5)
        XCTAssertEqual(m.frame.size, CGSize(width: 40, height: 20))
        let b = try layer(view, "b")
        XCTAssertEqual(b.anchorPoint, CGPoint(x: 1, y: 0.5))
        let g0 = try layer(view, "g")
        XCTAssertEqual(b.frame, g0.frame, "anchors don't move the frame")
        XCTAssertNotNil(b.compositingFilter)
        let g = try layer(view, "g")
        let filters = try XCTUnwrap(g.backgroundFilters as? [CIFilter])
        XCTAssertEqual(filters.count, 2)
        XCTAssertEqual(filters[0].value(forKey: kCIInputRadiusKey) as? CGFloat, LoomLimits.of(.untrusted).blur)
    }

    func testAdditiveBlendUpdatesAndClearsOnTheSameLayer() throws {
        let view = try render("""
        state mode = "plusL"
        Rect().frame(width: 40, height: 20).fill("blue").blend(mode).id("light")
        """)
        let light = try layer(view, "light")
        XCTAssertEqual(light.compositingFilter as? String, "plusL")
        view.runtime.set("mode", .string("linearDodge"))
        view.updateNow()
        XCTAssertEqual((light.compositingFilter as? CIFilter)?.name, "CILinearDodgeBlendMode")
        view.runtime.set("mode", .string(""))
        view.updateNow()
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
        let blend = try XCTUnwrap(try layer(view, "light").compositingFilter)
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
        XCTAssertEqual(try layer(view, "screen").compositingFilter as? String, "screenBlendMode")
        XCTAssertEqual(try layer(view, "light").superlayer, try layer(view, "wrapper"))
        let i = (20 * 40 + 20) * 4
        var pixels = try probe.pixels()
        XCTAssertEqual([pixels[i + 2], pixels[i + 1], pixels[i]], [117, 237, 255])
        view.runtime.set("screen", .string("screen"))
        view.updateNow()
        pixels = try probe.pixels()
        XCTAssertEqual([pixels[i + 2], pixels[i + 1], pixels[i]], [111, 183, 255])
    }

    func testPathStrokeDashCapsAndMorph() throws {
        let view = try render("""
        state t = false
        Path(t ? "M0 0 L10 10 L20 0" : "M0 0 L10 0 L20 0").frame(width: 40, height: 40).border("blue", 2).stroke(start: 0, end: t ? 1 : 0.5).dash([4, 2]).lineCap("round").lineJoin("bevel").fillRule("evenOdd").animation(0.3).id("p")
        """)
        let l = try layer(view, "p")
        let shape = try XCTUnwrap(l.sublayers?.first { $0 is LoomPathLayer } as? LoomPathLayer)
        XCTAssertEqual(shape.strokeEnd, 0.5)
        XCTAssertEqual(shape.lineDashPattern, [4, 2])
        XCTAssertEqual(shape.lineCap, .round)
        XCTAssertEqual(shape.lineJoin, .bevel)
        XCTAssertEqual(shape.fillRule, .evenOdd)
        view.runtime.set("t", .bool(true))
        view.updateNow()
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
        let text = try XCTUnwrap(view.attachmentLayers(id: "reveal").first { $0.mask != nil })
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
            Rect().frame(width: 20, height: 20).speed(0.5).timeOffset(0.2).id("s")
            Rect().frame(width: 20, height: 20).keyframes(opacity: [0, 1], duration: 2).scrub(by: p).id("k")
        }
        """)
        let s = try layer(view, "s")
        XCTAssertEqual(s.speed, 0.5)
        XCTAssertEqual(s.timeOffset, 0.2, accuracy: 1e-6)
        let k = try layer(view, "k")
        XCTAssertEqual(k.speed, 0)
        XCTAssertEqual(k.timeOffset, 0.5, accuracy: 1e-6)
        let a = try XCTUnwrap(k.animation(forKey: "loom.kf.opacity"))
        XCTAssertFalse(a.isRemovedOnCompletion)
        view.runtime.set("p", .double(1))
        view.updateNow()
        XCTAssertEqual(k.timeOffset, 2, accuracy: 1e-6)
    }

    func testCircleSizeKeyframesKeepTheCircleRound() throws {
        let view = try render("""
        ZStack(alignment: .topLeading) {
            Circle().border("accent", width: 3).frame(width: 12, height: 12).anchor(.center)
                .keyframes(width: [4, 12, 20], height: [4, 12, 20], times: [0, 0.25, 1], duration: 1, repeat: true).id("ring")
            Circle().frame(width: 10, height: 10).keyframes(height: [10, 30], duration: 1).id("tall")
            Rect().cornerRadius(2).frame(width: 10, height: 10).keyframes(width: [10, 30], duration: 1).id("bar")
        }
        """)
        let ring = try XCTUnwrap(try layer(view, "ring").animation(forKey: "loom.kf.cornerRadius") as? CAKeyframeAnimation)
        XCTAssertEqual(ring.values as? [NSNumber], [2, 6, 10])
        XCTAssertEqual(ring.keyTimes, [0, 0.25, 1])
        XCTAssertEqual(ring.repeatCount, .infinity)
        let tall = try XCTUnwrap(try layer(view, "tall").animation(forKey: "loom.kf.cornerRadius") as? CAKeyframeAnimation)
        XCTAssertEqual(tall.values as? [NSNumber], [5, 5])
        XCTAssertNil(try layer(view, "bar").animation(forKey: "loom.kf.cornerRadius"))
    }


    func testRowsScrolledAwayLeaveTheInactivePauseSet() throws {
        let view = try render("""
        ScrollView {
            List(spacing: 0) {
                for i in range(200) {
                    ZStack(alignment: .topLeading) {
                        Circle().frame(width: 10, height: 10).keyframes(scale: [1, 0.5], duration: 1, repeat: true).id("d\\(i)")
                    }.frame(height: 40).fillWidth().id("r\\(i)")
                }
            }
        }
        """)
        view.pausesWhenInactive = true
        let first = try layer(view, "d0")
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
                        Circle().frame(width: 10, height: 10).keyframes(scale: [1, 0.5], duration: 1, repeat: true).id("d\\(i)")
                        Rect().frame(width: 10, height: 10).id("s\\(i)")
                    }
                }.frame(height: 20).fillWidth().id("r\\(i)")
            }
        }
        """)
        view.pausesWhenInactive = true
        XCTAssertEqual(view.renderer.pausedLayers.allObjects.count, 2)
        view.runtime.set("rows", .list([0, 1, 2, 3].map { Value.int($0) }))
        view.updateNow()
        let dots = try (0..<4).map { try layer(view, "d\($0)") }
        XCTAssertTrue(dots.allSatisfy { $0.speed == 0 && view.renderer.pausedLayers.contains($0) })
        XCTAssertEqual(view.renderer.pausedLayers.allObjects.count, 4)
        XCTAssertEqual(try layer(view, "s3").speed, 1)
        view.pausesWhenInactive = false
        XCTAssertTrue(dots.allSatisfy { $0.speed == 1 })
        XCTAssertTrue(view.renderer.pausedLayers.allObjects.isEmpty)
    }

    func testTransitionsDoNotStallOnLayersPausedWhileInactive() throws {
        let view = try rendered("""
        state shown = false
        ZStack {
            if shown {
                Circle().frame(width: 10, height: 10).keyframes(scale: [1, 0.5], duration: 1, repeat: true).transition("fade").animation(duration: 0.3, curve: "easeOut").id("d")
            }
        }
        """, width: 300, height: 300, trust: .app, encoded: true)
        view.pausesWhenInactive = true
        keepWindow(view, style: [.titled])
        view.runtime.set("shown", .bool(true))
        view.updateNow()
        let dot = try layer(view, "d")
        XCTAssertEqual(dot.speed, 0)
        XCTAssertTrue(dot.animationNames.contains(where: dot.repeatsForever))
        XCTAssertNil(dot.animation(forKey: "appear"))
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertNil(dot.animation(forKey: "retire"))
    }

    func testALeavingLayerGoesWhenAnInactiveWindowPausesItsParent() throws {
        let view = try render("""
        state shown = true
        ZStack {
            if shown { Circle().frame(width: 10, height: 10).transition("slideRight|slideLeft").animation(duration: 60, curve: "easeOut").id("d") }
        }.frame(width: 40, height: 40).keyframes(scale: [1, 0.5], duration: 1, repeat: true)
        """)
        let dot = try layer(view, "d")
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertNotNil(dot.superlayer)
        view.pausesWhenInactive = true
        XCTAssertNil(dot.superlayer)
    }

    func testUntrustedKeyframesAreCapped() throws {
        let view = try render("""
        Rect().frame(width: 20, height: 20).keyframes(opacity: [0, 1], duration: 1000, repeat: true).id("k")
        """, trust: .untrusted)
        let a = try XCTUnwrap(try layer(view, "k").animation(forKey: "loom.kf.opacity"))
        XCTAssertEqual(a.duration, LoomLimits.of(.untrusted).duration)
        XCTAssertEqual(a.repeatCount, LoomLimits.of(.untrusted).repeats)
    }

    func testTrustSetAfterTheFirstRenderLiftsTheLimits() throws {
        let view = try render("""
        VStack { Rect().frame(width: 20, height: 20).keyframes(opacity: [0, 1], duration: 1, repeat: true).id("k") }
        """, trust: .untrusted)
        XCTAssertEqual(try layer(view, "k").animation(forKey: "loom.kf.opacity")?.repeatCount, LoomLimits.of(.untrusted).repeats)
        view.session.trust = .app
        view.updateNow()
        XCTAssertEqual(try layer(view, "k").animation(forKey: "loom.kf.opacity")?.repeatCount, .infinity)
    }

    func testSubtreeMask() throws {
        let view = try render("""
        state wide = false
        VStack { Rect().frame(width: 100, height: 60).fill("red").mask { Circle().frame(width: wide ? 60 : 30, height: wide ? 60 : 30).id("hole") }.id("masked") }
        """)
        let hole = try layer(view, "hole")
        let wrapper = try layer(view, "masked")
        let mask = try XCTUnwrap(wrapper.mask)
        XCTAssertTrue(hole.superlayer?.superlayer === mask)
        XCTAssertEqual(mask.frame, wrapper.bounds)
        XCTAssertEqual(wrapper.bounds.size, CGSize(width: 100, height: 60))
        view.runtime.set("wide", .bool(true))
        view.updateNow()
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
        view.runtime.set("on", .bool(false))
        view.updateNow()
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
        let text = try XCTUnwrap(view.attachmentLayers(id: "copy").first { $0.mask != nil })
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
        let text = try XCTUnwrap(view.attachmentLayers(id: "copy").first { $0.mask != nil })
        let box = view.text.box(try XCTUnwrap(view.element(id: "copy")), maxWidth: text.bounds.width)
        let origin = TextLayer.origin(box, bounds: text.bounds, inset: Insets(), align: box.key.align)
        let path = box.revealPaths([1], origin: origin, bounds: text.bounds)[0]
        func letter(_ index: Int) -> CGPoint {
            let middle = (CTLineGetOffsetForStringIndex(box.lines[0], index, nil) + CTLineGetOffsetForStringIndex(box.lines[0], index + 1, nil)) / 2
            return CGPoint(x: origin.x + box.origins[0].x + middle, y: text.bounds.midY)
        }
        XCTAssertTrue(path.contains(letter(0)))
        XCTAssertFalse(path.contains(letter(1)))
        XCTAssertFalse(path.contains(letter(8)))
    }

    /// The glass a page draws by default, in day and night: the layers under each glass node and the colours of a picture.
    /// A change of the glass code can be held against this output.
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
        func colour(_ image: CGImage, _ rect: CGRect) throws -> String {
            let part = try XCTUnwrap(image.cropping(to: rect.applying(CGAffineTransform(scaleX: 2, y: 2))))
            let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
            let context = try XCTUnwrap(CGContext(data: nil, width: part.width, height: part.height, bitsPerComponent: 8, bytesPerRow: 0,
                                                  space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            context.draw(part, in: CGRect(x: 0, y: 0, width: part.width, height: part.height))
            let bytes = try XCTUnwrap(context.makeImage()?.dataProvider?.data) as Data
            let means: [String] = (0..<3).map { (channel: Int) -> String in
                var sum = 0.0
                for row in 0..<part.height {
                    for column in 0..<part.width { sum += Double(bytes[row * context.bytesPerRow + column * 4 + channel]) }
                }
                return String(format: "%.1f", sum / Double(part.width * part.height))
            }
            return means.joined(separator: "/")
        }
        func number(_ value: CGFloat) -> String { String(format: "%.1f", Double(value)) }
        func paint(_ color: CGColor?) -> String { color?.components?.map(number).joined(separator: "/") ?? "-" }
        func names(_ filters: [Any]?) -> String { (filters ?? []).compactMap { ($0 as? NSObject)?.value(forKey: "name") as? String }.joined(separator: "+") }
        func tree(_ layer: CALayer, _ depth: Int) -> [String] {
            let f = layer.frame
            var line = String(repeating: "  ", count: depth) + "\(type(of: layer)) "
            line += [f.minX, f.minY, f.width, f.height].map(number).joined(separator: ",")
            line += " radius \(number(layer.cornerRadius)) opacity \(number(CGFloat(layer.opacity)))"
            line += " fill \(paint(layer.backgroundColor)) border \(number(layer.borderWidth)) \(paint(layer.borderColor))"
            line += " filters \(names(layer.filters)) backdrop \(names(layer.backgroundFilters))"
            return [line] + (layer.sublayers ?? []).flatMap { tree($0, depth + 1) }
        }
        var bars: [String] = []
        try LoomPlatformView.withSoftwareSnapshot {
            for (name, theme) in [("day", LoomTheme.light), ("night", LoomTheme.dark)] {
                let view = try openPage(source, width: 360, height: 480, theme: theme, encoded: true)
                let window = makeWindow(view)
                defer { window.close() }
                view.updateNow()
                func first(_ element: Element) -> Element? { element.kind.isScroll ? element : element.children.lazy.compactMap(first).first }
                view.scroll(try XCTUnwrap(first(view.tree)), toOffset: 200, animated: false)
                view.updateNow()
                CATransaction.flush()
                for id in ["bar", "left", "right", "send"] {
                    let node = try layer(view, id)
                    XCTAssertNotNil(node.surface?.glass, "\(name) \(id)")
                    print("default glass \(name) \(id):\n" + tree(node, 1).joined(separator: "\n"))
                }
                let image = try XCTUnwrap(view.snapshotImage(scale: 2), name)
                let colours = try regions.map { region in "\(region.0) " + (try colour(image, region.1)) }
                print("default glass \(name) colours: " + colours.joined(separator: ", "))
                bars.append(colours[0])
            }
        }
        XCTAssertNotEqual(bars[0], bars[1])
    }
}

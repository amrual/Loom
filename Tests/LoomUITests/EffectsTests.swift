import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class EffectsTests: XCTestCase {
    func render(_ source: String, images: [String: CGImage] = [:]) throws -> (LoomMacPageView, NSWindow) {
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        var theme = LoomTheme.light
        theme.images = { images[$0] }
        let view = openPage(document: doc, theme: theme, frame: NSRect(x: 0, y: 0, width: 300, height: 300))
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    func layer(_ view: LoomMacPageView, id: String) throws -> LoomLayer {
        try XCTUnwrap(element(view, id: id).renderObject as? LoomLayer)
    }

    func testBlurRotation3DAndMasks() throws {
        let image = CGContext(data: nil, width: 4, height: 4, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!.makeImage()!
        let (view, window) = try render("""
        VStack {
            Rect().frame(width: 40, height: 40).fill("red").blur(5).id("blur")
            Rect().frame(width: 40, height: 40).fill("red").offset(x: 3).rotation3D(30, axis: "y", perspective: 400).id("rot")
            Rect().frame(width: 60, height: 40).fill("red").mask("circle").id("circle")
            Rect().frame(width: 40, height: 40).fill("red").mask(image: "star").id("image")
        }
        """, images: ["star": image])
        XCTAssertTrue(view.layerUsesCoreImageFilters)
        XCTAssertEqual(try layer(view, id: "blur").filters?.count, 1)
        let t = try layer(view, id: "rot").transform
        XCTAssertEqual(t.m34, -1 / 400 * cos(30 * .pi / 180), accuracy: 0.0001)
        XCTAssertEqual(t.m41, 3, accuracy: 0.001)
        let circle = try XCTUnwrap(try layer(view, id: "circle").mask as? LoomPathLayer)
        XCTAssertEqual(circle.path?.boundingBox, CGRect(x: 10, y: 0, width: 40, height: 40))
        XCTAssertTrue(try layer(view, id: "image").mask?.contents as! CGImage === image)
        _ = window
    }

    func testPathScalesIntoItsFrame() throws {
        let (view, window) = try render("""
        VStack { Path("M0 0 L10 0 L5 8 Z").frame(width: 20, height: 40).fill("red").border("blue", 2).id("tri") }
        """)
        let l = try layer(view, id: "tri")
        let shape = try XCTUnwrap(l.sublayers?.first as? LoomPathLayer)
        let box = try XCTUnwrap(shape.path?.boundingBox)
        XCTAssertEqual(box.width, 20, accuracy: 0.001)
        XCTAssertEqual(box.height, 16, accuracy: 0.001)
        XCTAssertEqual(box.minY, 12, accuracy: 0.001)
        XCTAssertEqual(shape.fillColor, LoomTheme.light.colors["red"])
        XCTAssertEqual(shape.lineWidth, 2)
        XCTAssertNil(l.backgroundColor)
        XCTAssertEqual(l.borderWidth, 0)
        XCTAssertNotNil(LoomPathData.path("m1 1 h4 v4 c0 1 1 1 1 0 q1 1 2 0 z"))
        XCTAssertNil(LoomPathData.path("M0 0 X3"))
        _ = window
    }

    func testPathDataFollowsSVGForSmoothCurvesArcsAndClose() throws {
        func same(_ a: String, _ b: String, file: StaticString = #filePath, line: UInt = #line) throws {
            let x = try XCTUnwrap(LoomPathData.parsePath(a), a, file: file, line: line)
            let y = try XCTUnwrap(LoomPathData.parsePath(b), b, file: file, line: line)
            XCTAssertEqual(x, y, "\(a) vs \(b)", file: file, line: line)
        }
        try same("M0 0 C10 0 20 10 20 20 S30 40 40 40", "M0 0 C10 0 20 10 20 20 C20 30 30 40 40 40")
        try same("M0 0 C10 0 20 10 20 20 s10 20 20 20", "M0 0 C10 0 20 10 20 20 C20 30 30 40 40 40")
        try same("M0 0 L5 5 S10 10 20 20", "M0 0 L5 5 C5 5 10 10 20 20")
        try same("M0 0 Q10 10 20 0 T40 0 t20 0", "M0 0 Q10 10 20 0 Q30 -10 40 0 Q50 10 60 0")
        try same("M0 0 L10 0 T20 0", "M0 0 L10 0 Q10 0 20 0")
        try same("M10 10 L20 10 L20 20 Z l5 0", "M10 10 L20 10 L20 20 Z M10 10 L15 10")
        try same("M10 10 L20 10 L20 20 z m5 0 l1 1", "M10 10 L20 10 L20 20 Z M15 10 L16 11")
        try same("M.5.5L1e1-2", "M0.5 0.5 L10 -2")
        try same("m1 1 2 2 3 3", "M1 1 L3 3 L6 6")
        try same("M0 0a10 10 0 0120 0", "M0 0 a10 10 0 0 1 20 0")
        try same("M0 0 A0 10 0 0 1 20 0", "M0 0 L20 0")

        let half = try XCTUnwrap(LoomPathData.parsePath("M0 0 A10 10 0 0 1 20 0"))
        let box = half.boundingBoxOfPath
        XCTAssertEqual(box.minX, 0, accuracy: 0.01)
        XCTAssertEqual(box.maxX, 20, accuracy: 0.01)
        XCTAssertEqual(box.minY, -10, accuracy: 0.05)
        XCTAssertEqual(box.maxY, 0, accuracy: 0.01)
        XCTAssertEqual(half.currentPoint.x, 20, accuracy: 1e-9)
        let other = try XCTUnwrap(LoomPathData.parsePath("M0 0 A10 10 0 0 0 20 0")).boundingBoxOfPath
        XCTAssertEqual(other.maxY, 10, accuracy: 0.05)
        let scaled = try XCTUnwrap(LoomPathData.parsePath("M0 0 A1 1 0 0 1 20 0")).boundingBoxOfPath
        XCTAssertEqual(scaled.minY, -10, accuracy: 0.05)
        let large = try XCTUnwrap(LoomPathData.parsePath("M0 0 A20 20 0 1 1 20 0")).boundingBoxOfPath
        XCTAssertGreaterThan(large.height, 30)
        let rotated = try XCTUnwrap(LoomPathData.parsePath("M0 0 A20 10 90 0 1 0 40")).boundingBoxOfPath
        XCTAssertEqual(rotated.width, 10, accuracy: 0.05)
        XCTAssertEqual(rotated.height, 40, accuracy: 0.05)

        XCTAssertNil(LoomPathData.parsePath("L10 10"))
        XCTAssertNil(LoomPathData.parsePath("M0 0 Z 5"))
        XCTAssertNil(LoomPathData.parsePath("M0 0 A10 10 0 2 1 20 0"))
        XCTAssertNil(LoomPathData.parsePath("M0 0 L"))
        XCTAssertNil(LoomPathData.parsePath("5 5"))
    }

    func testPathViewsCompileAndDrawArcsAndSmoothCurves() throws {
        let document = try LoomCompiler.compile("""
        ZStack(alignment: .topLeading) {
            Path("M0 10 A10 10 0 0 1 20 10 S30 20 40 10 T60 10 Z").fill("#3366cc").frame(width: 60, height: 20)
        }.fillWidth().fillHeight()
        """)
        let ink = LoomContextInk(document: document)
        ink.prepare(state: [:], size: CGSize(width: 60, height: 20), theme: .light)
        let context = try XCTUnwrap(CGContext(data: nil, width: 60, height: 20, bitsPerComponent: 8, bytesPerRow: 240,
                                              space: try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        XCTAssertTrue(ink.draw(in: context, dirtyRect: CGRect(x: 0, y: 0, width: 60, height: 20), flipped: false))
        let bytes = try XCTUnwrap(context.makeImage()?.dataProvider?.data) as Data
        XCTAssertGreaterThan(stride(from: 3, to: bytes.count, by: 4).filter { bytes[$0] > 0 }.count, 100)
    }

    func testEffectsRoundTripAndStayRare() throws {
        let doc = try LoomCompiler.compile("VStack { Rect().gradient(colors: [\"red\"]).blur(2).rotation3D(10).mask(\"capsule\").shadow(color: \"black\", radius: 3) Text(\"a\") }")
        XCTAssertEqual(try Document(data: doc.encoded()), doc)
        let rt = LoomTestPage(document: doc)
        var rect: Element?
        var text: Element?
        rt.root.forEachDescendant { if $0.kind == .rect { rect = $0 } else if $0.kind == .text { text = $0 } }
        XCTAssertTrue(rect?.storedStyle.needsLayer ?? false)
        XCTAssertEqual(rect?.style.blur, 2)
        XCTAssertFalse(text?.storedStyle.needsLayer ?? true)
        XCTAssertLessThanOrEqual(class_getInstanceSize(Element.self), 600)
    }

    func testAStraightPathScalesIntoItsFrame() throws {
        let (view, window) = try render("""
        VStack {
            Path("M0 0 L10 0").frame(width: 60, height: 20).border("red", 2).id("flat")
            Path("M3 5 L3 15").frame(width: 20, height: 40).border("red", 2).id("upright")
        }
        """)
        for (id, expected) in [("flat", CGRect(x: 0, y: 10, width: 60, height: 0)), ("upright", CGRect(x: 10, y: 0, width: 0, height: 40))] {
            let shape = try XCTUnwrap(try layer(view, id: id).sublayers?.first as? LoomPathLayer)
            let box = try XCTUnwrap(shape.path?.boundingBoxOfPath)
            XCTAssertEqual(box.minX, expected.minX, accuracy: 0.001, id)
            XCTAssertEqual(box.minY, expected.minY, accuracy: 0.001, id)
            XCTAssertEqual(box.width, expected.width, accuracy: 0.001, id)
            XCTAssertEqual(box.height, expected.height, accuracy: 0.001, id)
        }
        _ = window
    }

    func testAProtectedViewIsHiddenUntilItsCaptureMaskArrivesAndKeepsItsShape() throws {
        guard LoomCaptureMask.isAvailable else { throw XCTSkip("capture masks need macOS 10.15") }
        for shape in ["cornerRadius(topLeading: 16, topTrailing: 4).clip()", "mask { Circle().fill(\"red\") }"] {
            let view = openPage(document: try LoomCompiler.compile("""
            ZStack { ZStack { Rect().fill("red").frame(width: 80, height: 60) }.\(shape).preventsCapture().frame(width: 40, height: 40).id("photo") }
            """), frame: NSRect(x: 0, y: 0, width: 100, height: 100), trust: .app, rendersInitially: false)
            view.updateNow()
            let photo = try layer(view, id: "photo")
            XCTAssertTrue(photo.mask is LoomCaptureMask.Placeholder, shape)
            LoomCaptureMask.drainForTesting()
            let deadline = Date(timeIntervalSinceNow: 5)
            while !(photo.mask is LoomCaptureMask), Date() < deadline { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01)) }
            let capture = try XCTUnwrap(photo.mask as? LoomCaptureMask, shape)
            XCTAssertEqual(capture.mask?.frame, CGRect(x: 0, y: 0, width: 40, height: 40), shape)
        }
    }
}

final class EffectMotionTests: LoomUITestCase {
    private func render(_ box: String, onScreen: Bool = false) throws -> LoomMacPageView {
        let view = try openPage("""
        state on = false
        ZStack(alignment: .topLeading) { \(box).animation(duration: 1, curve: "linear").id("box") }
        """, width: 200, height: 100, trust: .app)
        if onScreen {
            keepWindow(view)
        }
        view.updateNow()
        if onScreen { CATransaction.flush() }
        return view
    }

    private func layer(_ view: LoomMacPageView) throws -> LoomLayer {
        try XCTUnwrap(view.element(id: "box")?.renderObject as? LoomLayer)
    }

    private func turn(_ view: LoomMacPageView, on: Bool = true) {
        set(view, "on", .bool(on))
    }

    private func width(_ path: Any?) throws -> CGFloat {
        (try XCTUnwrap(path) as! CGPath).boundingBoxOfPath.width
    }

    private func corners(_ path: Any?) throws -> Int {
        var count = 0
        (try XCTUnwrap(path) as! CGPath).applyWithBlock { _ in count += 1 }
        return count
    }

    func testAShadowGrowsTogetherWithItsView() throws {
        for shadow in ["shadow(6)", "shadow(color: \"black\", radius: 4, y: 4)"] {
            for (from, to) in [(6, 6), (0, 12), (12, 0)] {
                let view = try render("Rect().fill(\"yellow\").cornerRadius(on ? \(to) : \(from)).\(shadow).frame(width: on ? 140 : 40, height: 40)")
                let box = try layer(view), name = "\(shadow), corners from \(from) to \(to)"
                turn(view)
                let growth = try XCTUnwrap(box.animation(forKey: "shadowPath") as? CABasicAnimation, name)
                XCTAssertEqual(try width(growth.fromValue), 40, name)
                XCTAssertEqual(try width(growth.toValue), 140, name)
                XCTAssertEqual(try corners(growth.fromValue), try corners(growth.toValue), name)
                XCTAssertEqual(try width(box.shadowPath), 140, name)
                XCTAssertEqual(growth.duration, 1, name)
            }
        }
    }

    func testAShadowThatAppearsStartsWithTheSizeOnScreen() throws {
        for shadow in ["shadow(on ? 6 : 0)", "shadow(color: \"black\", radius: 4, y: 4, opacity: on ? 0.2 : 0)"] {
            let view = try render("Rect().fill(\"yellow\").cornerRadius(6).\(shadow).frame(width: on ? 140 : 40, height: 40)", onScreen: true)
            let box = try layer(view)
            for _ in 0..<2 {
                turn(view)
                let growth = try XCTUnwrap(box.animation(forKey: "shadowPath") as? CABasicAnimation, shadow)
                XCTAssertEqual(try width(growth.fromValue), 40, accuracy: 8, shadow)
                XCTAssertEqual(try width(growth.toValue), 140, shadow)
                box.removeAllAnimations()
                turn(view, on: false)
                box.removeAllAnimations()
                CATransaction.flush()
            }
        }
    }

    func testTheShadowOfAListRowGrowsTogetherWithTheRow() throws {
        let view = try openPage("""
        state on = false
        ScrollView { List { VStack { Rect().frame(width: 10, height: on ? 60 : 20); if on { Rect().frame(width: 5, height: 5) } }.fillWidth().background("yellow").shadow(6).id("box") } }
        """, width: 200, height: 100, trust: .app)
        view.structuralAnimation = 0.2
        view.updateNow()
        let row = try layer(view)
        turn(view)
        XCTAssertNotNil(row.animation(forKey: "bounds"))
        let growth = try XCTUnwrap(row.animation(forKey: "shadowPath") as? CABasicAnimation, "the shadow follows the row")
        XCTAssertEqual((growth.fromValue as! CGPath).boundingBoxOfPath.height, 20)
        XCTAssertEqual(growth.duration, 0.2)
    }

    func testAGradientGrowsTogetherWithItsView() throws {
        let view = try render("Rect().gradient(colors: [\"red\", \"blue\"]).cornerRadius(on ? 20 : 4).frame(width: on ? 140 : 40, height: 40)")
        let gradient = try XCTUnwrap(try layer(view).sublayers?.first { $0 is LoomGradientLayer })
        turn(view)
        let growth = try XCTUnwrap(gradient.animation(forKey: "bounds") as? CABasicAnimation, "the gradient follows the size")
        XCTAssertEqual((growth.fromValue as? NSValue)?.rectValue.width, 40)
        XCTAssertEqual(gradient.bounds.width, 140)
        XCTAssertNotNil(gradient.animation(forKey: "position"))
        let rounding = try XCTUnwrap(gradient.animation(forKey: "cornerRadius") as? CABasicAnimation, "the gradient follows the corners")
        XCTAssertEqual((rounding.fromValue as? NSNumber)?.doubleValue, 4)
        XCTAssertEqual(gradient.cornerRadius, 20)
    }

    func testAGradientThatReplacesAFillStartsWithItsSizeAndCorners() throws {
        let view = try render("Rect().fill(\"yellow\").gradient(on ? [\"colors\": [\"red\", \"blue\"]] : nil).cornerRadius(10).frame(width: on ? 140 : 40, height: 40)", onScreen: true)
        turn(view)
        let gradient = try XCTUnwrap(try layer(view).sublayers?.first { $0 is LoomGradientLayer })
        let growth = try XCTUnwrap(gradient.animation(forKey: "bounds") as? CABasicAnimation, "the gradient starts with the size of the fill")
        XCTAssertEqual((growth.fromValue as? NSValue)?.rectValue.width, 40)
        XCTAssertEqual(gradient.cornerRadius, 10)
        XCTAssertNil(gradient.animation(forKey: "cornerRadius"), "the corners were round before")
    }

    func testAMatchedGradientGrowsOutOfTheOldView() throws {
        let view = try openPage("""
        state on = false
        ZStack(alignment: .topLeading) {
            if on {
                Rect().gradient(colors: ["red", "blue"]).frame(width: 140, height: 80).matchedGeometry("card").animation(duration: 1, curve: "linear").id("box")
            } else {
                Rect().gradient(colors: ["red", "blue"]).frame(width: 40, height: 30).matchedGeometry("card").animation(duration: 1, curve: "linear")
            }
        }
        """, width: 200, height: 100, trust: .app)
        view.structuralAnimation = 0
        view.updateNow()
        turn(view)
        let gradient = try XCTUnwrap(try layer(view).sublayers?.first { $0 is LoomGradientLayer })
        let growth = try XCTUnwrap(gradient.animation(forKey: "bounds") as? CABasicAnimation, "the gradient follows the size")
        XCTAssertEqual((growth.fromValue as? NSValue)?.rectValue.size, CGSize(width: 40, height: 30))
        XCTAssertEqual((gradient.animation(forKey: "position") as? CABasicAnimation)?.fromValue as? CGPoint, CGPoint(x: 20, y: 15))
        XCTAssertEqual(gradient.frame, CGRect(x: 0, y: 0, width: 140, height: 80))
    }

    func testACornerClipGrowsTogetherWithItsView() throws {
        let view = try render("ZStack { Rect().fill(\"red\").frame(width: 160, height: 40) }.cornerRadius(topLeading: 16, topTrailing: 6).clip().frame(width: on ? 140 : 60, height: 40)")
        let clip = try XCTUnwrap(try layer(view).mask as? LoomPathLayer)
        turn(view)
        XCTAssertTrue(try layer(view).mask === clip)
        let growth = try XCTUnwrap(clip.animation(forKey: "path") as? CABasicAnimation, "the clip follows the size")
        XCTAssertEqual(try width(growth.fromValue), 60)
        XCTAssertEqual(try width(clip.path), 140)
    }

    func testABoxKeepsItsFillWhenItsCornersBecomeEqual() throws {
        let view = try render("Rect().fill(\"#0000ff\").border(\"#000000\", 2).cornerRadius(18).cornerRadius(bottomLeading: on ? 18 : 4).frame(width: 80, height: 40)")
        let box = try layer(view)
        turn(view)
        XCTAssertTrue(box.sublayers?.isEmpty ?? true)
        XCTAssertEqual(box.backgroundColor?.components, [0, 0, 1, 1])
        if let colour = box.animation(forKey: "backgroundColor") as? CABasicAnimation {
            let start = try XCTUnwrap(colour.fromValue, "the background starts from nothing and blinks")
            XCTAssertEqual((start as! CGColor).components, [0, 0, 1, 1])
        }
        XCTAssertNil(box.animation(forKey: "cornerRadius"), "the corners start from square ones")
        XCTAssertNil(box.animation(forKey: "borderWidth"), "the border grows from nothing")
    }

    func testAShapeMaskGrowsTogetherWithItsView() throws {
        for mask in ["capsule", "circle"] {
            let view = try render("Rect().fill(\"red\").mask(\"\(mask)\").frame(width: on ? 60 : 30, height: on ? 60 : 30)")
            let shape = try XCTUnwrap(try layer(view).mask as? LoomPathLayer, mask)
            turn(view)
            let growth = try XCTUnwrap(shape.animation(forKey: "path") as? CABasicAnimation, mask)
            XCTAssertEqual(try width(growth.fromValue), 30, mask)
            XCTAssertEqual(try width(shape.path), 60, mask)
        }
    }

    func testAPathAnimatesItsColoursAndLineWidth() throws {
        for motion in ["", ".colorAnimation(duration: 0.5)"] {
            let view = try render("Path(\"M0 0 L10 0 L5 8 Z\").fill(on ? \"#ff0000\" : \"#0000ff\").border(on ? \"#00ff00\" : \"#000000\", on ? 6 : 1).frame(width: 40, height: 40)\(motion)")
            let shape = try XCTUnwrap(try layer(view).sublayers?.first { $0 is LoomPathLayer } as? LoomPathLayer)
            turn(view)
            let fill = try XCTUnwrap(shape.animation(forKey: "fillColor") as? CABasicAnimation, "the fill changes its colour smoothly")
            XCTAssertEqual((fill.fromValue as! CGColor).components, [0, 0, 1, 1])
            XCTAssertEqual(fill.duration, motion.isEmpty ? 1 : 0.5)
            let stroke = try XCTUnwrap(shape.animation(forKey: "strokeColor") as? CABasicAnimation, "the stroke changes its colour smoothly")
            XCTAssertEqual((stroke.fromValue as! CGColor).components, [0, 0, 0, 1])
            let line = try XCTUnwrap(shape.animation(forKey: "lineWidth") as? CABasicAnimation, "the stroke changes its width smoothly")
            XCTAssertEqual((line.fromValue as? NSNumber)?.doubleValue, 1)
            XCTAssertEqual(shape.lineWidth, 6)
        }
    }

    func testAPathFadesItsFillInAndOut() throws {
        let view = try render("Path(\"M0 0 L10 0 L5 8 Z\").fill(on ? \"clear\" : \"#0000ff\").frame(width: 40, height: 40)")
        let shape = try XCTUnwrap(try layer(view).sublayers?.first { $0 is LoomPathLayer } as? LoomPathLayer)
        for (on, from, to) in [(true, 1, 0), (false, 0, nil)] as [(Bool, CGFloat, CGFloat?)] {
            turn(view, on: on)
            let fade = try XCTUnwrap(shape.animation(forKey: "fillColor") as? CABasicAnimation, "on: \(on)")
            XCTAssertEqual((fade.fromValue as! CGColor).components, [0, 0, 1, from], "on: \(on)")
            XCTAssertEqual((fade.toValue as! CGColor?)?.components, to.map { [0, 0, 1, $0] }, "on: \(on)")
        }
        XCTAssertEqual(shape.fillColor?.components, [0, 0, 1, 1])
    }
}

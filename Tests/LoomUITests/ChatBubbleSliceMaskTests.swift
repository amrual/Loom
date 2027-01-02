import AppKit
import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class ChatBubbleSliceMaskTests: XCTestCase {
    private final class ScaleWindow: NSWindow {
        var scale: CGFloat = 1
        override var backingScaleFactor: CGFloat { scale }
    }

    private let size = CGSize(width: 143, height: 57)
    private let authoredSize = CGSize(width: 38, height: 32)
    private let slice = "slice 16 21 15 16"
    private let center = CGRect(x: (21 + 0.49) / 38, y: (16 + 0.49) / 32, width: 0.02 / 38, height: 0.02 / 32)

    private func bitmap(size: CGSize, scale: CGFloat) throws -> CGContext {
        let width = Int(size.width * scale), height = Int(size.height * scale)
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                              bytesPerRow: width * 4, space: space,
                                              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue))
        context.scaleBy(x: scale, y: scale)
        context.clear(CGRect(origin: .zero, size: size))
        return context
    }

    private func maskImage(scale: CGFloat) throws -> CGImage {
        let context = try bitmap(size: authoredSize, scale: scale)
        context.setFillColor(CGColor(gray: 0, alpha: 1))
        context.addPath(CGPath(roundedRect: CGRect(x: 6, y: 1, width: 31, height: 30),
                               cornerWidth: 9, cornerHeight: 9, transform: nil))
        context.fillPath()
        context.move(to: CGPoint(x: 1, y: 1))
        context.addQuadCurve(to: CGPoint(x: 7, y: 8), control: CGPoint(x: 6, y: 3))
        context.addLine(to: CGPoint(x: 12, y: 1))
        context.closePath()
        context.fillPath()
        return try XCTUnwrap(context.makeImage())
    }

    private func maskSpec(caps: Value, scale: Value, flip: Value = .bool(true), name: String = "bubble.mask") -> Value {
        .record(["image": .string(name), "slice": caps, "assetScale": scale, "flipOwner": flip])
    }

    private func fixture(assetScale: CGFloat, windowScale: CGFloat, sourceImage: CGImage? = nil,
                         initialMask: Value? = nil, retirementTransition: String? = nil,
                         attachToWindow: Bool = true, authoredBackdrop: String? = nil) throws -> (ScaleWindow, LoomMacPageView, CGImage, CGImage) {
        _ = NSApplication.shared
        let bubble = authoredBackdrop ?? """
        ZStack(alignment: .topLeading) {
            Image("bubble.fill").contentMode("stretch").frame(width: width, height: 57)
        }.frame(width: width, height: 57).mask(spec).preventsCapture(capture)
          .animation(duration: 1, curve: "linear", delay: delay)
          .keyframes(width: sizeKeyframes ? [143, 183, 143] : [], height: sizeKeyframes ? [57, 77, 57] : [],
                     times: [0, 0.5, 1], duration: 1, curve: "linear", delay: delay).id("bubble")
        """
        let content: String
        if let retirementTransition {
            content = """
            ZStack(alignment: .topLeading) {
                \(bubble)
                Rect().frame(width: 13, height: 13).fill(.accent).mask("capsule").offset(x: 213).id("ordinary")
            }.frame(width: 243, height: 57).animation(duration: 0.2, curve: "linear")
              .transition("\(retirementTransition)").id("family")
            """
        } else {
            content = bubble
        }
        let document = try LoomCompiler.compile("""
        state spec = null
        state present = true
        state capture = false
        state width = 143
        state delay = 0
        state sizeKeyframes = false
        ZStack(alignment: .topLeading) {
            if present {
                \(content)
            }
        }
        """)
        let mask = try sourceImage ?? maskImage(scale: assetScale)
        let fillBitmap = try bitmap(size: CGSize(width: 32, height: 32), scale: 1)
        fillBitmap.setFillColor(CGColor(red: 0.1, green: 0.65, blue: 0.3, alpha: 1))
        fillBitmap.fill(CGRect(x: 0, y: 0, width: 32, height: 32))
        let fill = try XCTUnwrap(fillBitmap.makeImage())
        var theme = LoomTheme.light
        theme.images = { name in name == "bubble.mask" ? mask : name == "bubble.fill" ? fill : nil }
        let view = openPage(document: document, theme: theme, initialState: [
            "spec": initialMask ?? maskSpec(caps: .string(slice), scale: .double(assetScale))
        ], frame: CGRect(x: 0, y: 0, width: size.width + 100, height: size.height), trust: .app, rendersInitially: false)
        let window = ScaleWindow(frame: view.frame)
        window.scale = windowScale
        window.colorSpace = .sRGB
        let host = FlippedContainer(frame: view.frame)
        host.wantsLayer = true
        window.contentView = host
        let clock = { [weak view] in view?.content.timeOffset ?? 0 }
        view.session.windowClock = (clock, clock, clock)
        view.content.timeOffset = 1000
        if attachToWindow {
            host.addSubview(view)
        }
        view.updateNow()
        if attachToWindow { LoomLayerTransaction.flush() }
        return (window, view, mask, fill)
    }

    private func pixels(_ layer: CALayer, scale: CGFloat) throws -> Data {
        let context = try bitmap(size: size, scale: scale)
        layer.render(in: context)
        return Data(bytes: try XCTUnwrap(context.data), count: context.bytesPerRow * context.height)
    }

    func testSourceImageReusingASlicedLayerUsesTheWholeBitmap() throws {
        let images = FakeImageSource()
        var theme = LoomTheme.light
        let bubble = try maskImage(scale: 2)
        let name = "sliced." + UUID().uuidString
        theme.images = { $0 == name ? bubble : nil }
        let view = try rendered("""
        state name = "\(name)"
        state mode = "\(slice)"
        VStack { Image(name).contentMode(mode).frame(width: 90, height: 45).id("image") }
        """, width: 160, height: 60, theme: theme, images: images)
        var layer = try XCTUnwrap(view.attachmentLayers(id: "image").flatMap { $0.sublayers ?? [] }.first)
        XCTAssertEqual(layer.contentsCenter, center)
        let unit = CGRect(x: 0, y: 0, width: 1, height: 1)
        for synchronous in [true, false] {
            images.synchronous = synchronous
            view.runtime.set("name", .string("peer:1"))
            set(view, "mode", .string("stretch"))
            layer = try XCTUnwrap(view.attachmentLayers(id: "image").flatMap { $0.sublayers ?? [] }.first)
            if !synchronous {
                XCTAssertNil(layer.contents)
                try XCTUnwrap(images.loads.last).update(FakeImageSource.image("peer:1"), false)
            }
            XCTAssertTrue(layer.contents as AnyObject? === FakeImageSource.image("peer:1"))
            XCTAssertEqual(layer.contentsCenter, unit)
            view.runtime.set("name", .string(name))
            set(view, "mode", .string(slice))
            layer = try XCTUnwrap(view.attachmentLayers(id: "image").flatMap { $0.sublayers ?? [] }.first)
            XCTAssertEqual(layer.contentsCenter, center)
        }
    }

    func testUnmaskedSnapshotRenderPreservesTheLiveSliceMask() throws {
        let (_, view, _, _) = try fixture(assetScale: 1, windowScale: 1, attachToWindow: false)
        let layer = try XCTUnwrap(view.attachmentLayers(id: "bubble").first { $0.mask != nil })
        let mask = try XCTUnwrap(layer.mask)
        let context = try bitmap(size: size, scale: 1)

        LoomLayerTransaction.begin(animated: false)
        LoomLayerSnapshot.renderWithoutMask(layer, in: context)
        LoomLayerTransaction.commit()

        XCTAssertTrue(layer.mask === mask)
        XCTAssertTrue(layer.isGeometryFlipped)
    }

    private func reference(in window: ScaleWindow, fill: CGImage, mask: CGImage, assetScale: CGFloat) throws -> CALayer {
        let bounds = CGRect(origin: .zero, size: size)
        let backdrop = NSView(frame: bounds)
        backdrop.wantsLayer = true
        try XCTUnwrap(window.contentView).addSubview(backdrop)
        let owner = try XCTUnwrap(backdrop.layer)
        owner.isGeometryFlipped = true
        owner.masksToBounds = true
        let gradientHost = CALayer()
        gradientHost.anchorPoint = .zero
        gradientHost.frame = bounds
        owner.addSublayer(gradientHost)
        let fillLayer = CALayer()
        fillLayer.anchorPoint = .zero
        fillLayer.frame = bounds
        fillLayer.contentsScale = window.scale
        fillLayer.contentsGravity = .resize
        fillLayer.contents = fill
        gradientHost.addSublayer(fillLayer)
        let maskLayer = CALayer()
        maskLayer.anchorPoint = .zero
        maskLayer.frame = owner.bounds
        maskLayer.contentsScale = assetScale
        maskLayer.contentsGravity = .resize
        maskLayer.contentsCenter = center
        maskLayer.contents = mask
        owner.mask = maskLayer
        LoomLayerTransaction.flush()
        return owner
    }

    private func assertDirectMask(assetScale: CGFloat, windowScale: CGFloat) throws {
        let (window, view, mask, fill) = try fixture(assetScale: assetScale, windowScale: windowScale)
        defer { window.close() }
        let element = try XCTUnwrap(view.element(id: "bubble"))
        XCTAssertEqual(element.style.mask, maskSpec(caps: .string(slice), scale: .double(assetScale)))
        let owner = try XCTUnwrap(view.attachmentLayers(id: "bubble").first { $0.mask != nil })
        let direct = try XCTUnwrap(owner.mask)
        XCTAssertEqual(owner.bounds, CGRect(origin: .zero, size: size))
        XCTAssertEqual(view.text.scale, windowScale)
        XCTAssertTrue(owner.isGeometryFlipped)
        XCTAssertEqual(direct.frame, owner.bounds)
        XCTAssertEqual(direct.bounds, owner.bounds)
        XCTAssertEqual(direct.anchorPoint, .zero)
        XCTAssertEqual(direct.contentsScale, assetScale)
        XCTAssertEqual(direct.contentsGravity, .resize)
        XCTAssertEqual(direct.contentsCenter, center)
        XCTAssertTrue((direct.contents as AnyObject?) === mask)
        XCTAssertTrue(direct.sublayers?.isEmpty ?? true)

        let legacy = try reference(in: window, fill: fill, mask: mask, assetScale: assetScale)
        let legacyMask = try XCTUnwrap(legacy.mask)
        let root = try XCTUnwrap(window.contentView?.layer)
        XCTAssertFalse(legacyMask.contentsAreFlipped())
        XCTAssertFalse(direct.contentsAreFlipped())
        XCTAssertEqual(signedCorners(owner, direct, root), signedCorners(legacy, legacyMask, root))
        let expected = try pixels(legacy, scale: windowScale)
        let actual = try pixels(owner, scale: windowScale)
        XCTAssertEqual(actual, expected)

        func alpha(_ data: Data, _ x: CGFloat, _ y: CGFloat) -> UInt8 {
            let i = Int(y * windowScale) * Int(size.width * windowScale) + Int(x * windowScale)
            return data[i * 4 + 3]
        }
        XCTAssertEqual(alpha(actual, 1, 1), 0)
        XCTAssertLessThan(alpha(actual, 1, size.height - 2), alpha(actual, 4, size.height - 3))
        XCTAssertEqual(alpha(expected, 4, 2), 0)
        XCTAssertGreaterThan(alpha(expected, 4, size.height - 3), 127)
        XCTAssertEqual(alpha(actual, 4, 2), 0)
        XCTAssertGreaterThan(alpha(actual, 4, size.height - 3), 127)
        XCTAssertEqual(alpha(actual, 3, size.height / 2), 0)
        XCTAssertEqual(alpha(actual, 9, size.height / 2), 255)
        for x in [CGFloat(22), size.width / 2, size.width - 17] {
            XCTAssertEqual(alpha(actual, x, size.height / 2), 255)
        }

        legacyMask.contentsScale = windowScale
        if assetScale != windowScale { XCTAssertNotEqual(try pixels(legacy, scale: windowScale), expected) }
        legacy.mask = nil
        let negative = try pixels(legacy, scale: windowScale)
        XCTAssertNotEqual(negative, expected)
        XCTAssertEqual(alpha(negative, 1, 1), 255)
        XCTAssertEqual(alpha(negative, size.width / 2, size.height / 2), 255)

        set(view, "spec", .record(["image": .string("bubble.mask"), "slice": .string(slice), "assetScale": .double(assetScale)]))
        LoomLayerTransaction.flush()
        XCTAssertFalse(owner.isGeometryFlipped)
        let updated = try XCTUnwrap(owner.mask)
        XCTAssertTrue(updated.contentsAreFlipped())
        XCTAssertNotEqual(try pixels(owner, scale: windowScale), expected)
    }

    private func signedCorners(_ owner: CALayer, _ mask: CALayer, _ root: CALayer) -> [CGPoint] {
        [CGPoint(x: mask.frame.minX, y: mask.frame.minY), CGPoint(x: mask.frame.maxX, y: mask.frame.maxY)]
            .map { owner.convert($0, to: root) }
    }

    func testDirectMaskMatchesSingleLayerReferenceAtOneAndTwoTimesScale() throws {
        try assertDirectMask(assetScale: 1, windowScale: 1)
        try assertDirectMask(assetScale: 2, windowScale: 2)
    }

    private func maskedLayer(_ root: CALayer) -> CALayer? {
        if root.mask?.contents != nil { return root }
        return root.sublayers?.lazy.compactMap(maskedLayer).first
    }

    func testSingleImageBackdropMatchesWrappedBackdropAtFractionalGeometry() throws {
        for scale in [CGFloat(1), 2] {
            for (width, height, x, y) in [(120.375, 47.375, 9.375, 6.125), (120.1875, 46.1875, 9.125, 6.125)] {
                let fill = """
                Image("bubble.fill").contentMode("stretch").frame(width: \(width), height: \(height))
                """
                let effects = """
                .mask(spec).offset(x: \(x), y: \(y)).id("bubble")
                """
                let wrapped = """
                ZStack(alignment: .topLeading) {
                    \(fill)
                }.frame(width: \(width), height: \(height))\(effects)
                """
                let (oldWindow, oldView, mask, _) = try fixture(assetScale: scale, windowScale: scale, authoredBackdrop: wrapped)
                defer { oldWindow.close() }
                let (newWindow, newView, _, _) = try fixture(assetScale: scale, windowScale: scale, sourceImage: mask,
                                                                  authoredBackdrop: fill + effects)
                defer { newWindow.close() }
                oldView.backgroundToken = "clear"
                newView.backgroundToken = "clear"
                let old = try XCTUnwrap(maskedLayer(oldView.content))
                let new = try XCTUnwrap(maskedLayer(newView.content))
                XCTAssertTrue(new.sublayers?.contains { $0.contents != nil || $0.sublayers?.first?.contents != nil } == true)
                XCTAssertEqual(old.convert(old.bounds, to: oldView.content), new.convert(new.bounds, to: newView.content))
                let oldMask = try XCTUnwrap(old.mask)
                let newMask = try XCTUnwrap(new.mask)
                XCTAssertTrue(new.isGeometryFlipped)
                XCTAssertFalse(newMask.contentsAreFlipped())
                XCTAssertTrue((newMask.contents as AnyObject?) === mask)
                XCTAssertEqual(newMask.contentsScale, scale)
                XCTAssertEqual(newMask.contentsCenter, oldMask.contentsCenter)
                XCTAssertEqual(newMask.frame, oldMask.frame)

                let expected = try pixels(oldView.content, scale: scale)
                XCTAssertTrue(expected.enumerated().contains { $0.offset % 4 == 3 && $0.element == 255 })
                XCTAssertTrue(expected.enumerated().contains { $0.offset % 4 == 3 && $0.element == 0 })
                XCTAssertEqual(try pixels(newView.content, scale: scale), expected,
                               "Backdrop ink at \(scale)×, frame (\(x), \(y), \(width), \(height))")
            }
        }
    }

    func testAuthoredCapsKeepTheirPointSizesInAWindowWithADifferentScale() throws {
        try assertDirectMask(assetScale: 2, windowScale: 1)
    }

    func testAbsentAndInvalidSliceOptionsReuseTheRegularImageMaskPath() throws {
        let (window, view, mask, _) = try fixture(assetScale: 2, windowScale: 1)
        defer { window.close() }
        let owner = try XCTUnwrap(view.attachmentLayers(id: "bubble").first { $0.mask != nil })
        let direct = try XCTUnwrap(owner.mask)
        let invalid: [(Value, Value)] = [
            (.null, .double(2)), (.string(slice), .null),
            (.string("sliced 16 21 15 16"), .double(2)), (.string("slice16 21 15 16"), .double(2)),
            (.string("slice 16"), .double(2)), (.string("slice 16 21 15 16 1"), .double(2)),
            (.string("slice 16 21 15 16 garbage"), .double(2)), (.string("slice 16 -21 15 16"), .double(2)),
            (.string("slice 16 21 15 nan"), .double(2)), (.string("slice 16 21 16 16"), .double(2)),
            (.string("slice 16 22 15 16"), .double(2)),
            (.string(slice), .double(0)), (.string(slice), .double(-1)), (.string(slice), .double(.infinity)),
            (.string(slice), .double(.leastNonzeroMagnitude)), (.string(slice), .bool(true)), (.string(slice), .string("2"))
        ]
        var regular: CALayer?
        for (caps, scale) in invalid {
            set(view, "spec", maskSpec(caps: caps, scale: scale))
            let current = try XCTUnwrap(owner.mask)
            regular = current
            XCTAssertFalse(current === direct)
            XCTAssertFalse(owner.isGeometryFlipped)
            XCTAssertTrue((current.contents as AnyObject?) === mask)
            XCTAssertEqual(current.frame, owner.bounds)
            XCTAssertEqual(current.anchorPoint, CGPoint(x: 0.5, y: 0.5))
            XCTAssertEqual(current.contentsScale, 1)
            XCTAssertEqual(current.contentsGravity, .resizeAspect)
            XCTAssertEqual(current.contentsCenter, CGRect(x: 0, y: 0, width: 1, height: 1))
        }

        set(view, "spec", maskSpec(caps: .string(slice), scale: .int(2)))
        let restored = try XCTUnwrap(owner.mask)
        XCTAssertFalse(restored === regular)
        XCTAssertEqual(restored.anchorPoint, .zero)
        XCTAssertEqual(restored.contentsCenter, center)
        XCTAssertTrue(owner.isGeometryFlipped)

        set(view, "spec", maskSpec(caps: .string(slice), scale: .int(2), name: "missing"))
        XCTAssertNil(owner.mask?.contents)
        XCTAssertFalse(owner.isGeometryFlipped)
    }

    func testUncappedAxisStretchesAcrossThinSources() throws {
        for (dimensions, caps, expected) in [
            (CGSize(width: 0.5, height: 5), "slice 2 0 2 0", CGRect(x: 0, y: 2.49 / 5, width: 1, height: 0.02 / 5)),
            (CGSize(width: 5, height: 0.5), "slice 0 2 0 2", CGRect(x: 2.49 / 5, y: 0, width: 0.02 / 5, height: 1)),
            (CGSize(width: 0.5, height: 0.5), "slice 0 0 0 0", CGRect(x: 0, y: 0, width: 1, height: 1))
        ] {
            let context = try bitmap(size: dimensions, scale: 2)
            context.setFillColor(CGColor(gray: 0, alpha: 1))
            context.fill(CGRect(origin: .zero, size: dimensions))
            let image = try XCTUnwrap(context.makeImage())
            let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 1, sourceImage: image)
            defer { window.close() }
            set(view, "spec", maskSpec(caps: .string(caps), scale: .int(2)))
            let owner = try XCTUnwrap(view.attachmentLayers(id: "bubble").first)
            let mask = try XCTUnwrap(owner.mask)
            XCTAssertTrue(owner.isGeometryFlipped)
            XCTAssertEqual(mask.contentsCenter, expected)
            XCTAssertEqual(mask.contentsScale, 2)
            XCTAssertEqual(mask.contentsGravity, .resize)
            XCTAssertTrue((mask.contents as AnyObject?) === image)
        }
    }

    func testColdCaptureProtectsTheBubbleUntilItIsReplaced() throws {
        for duration in [0.0, 0.2] {
            let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2, retirementTransition: "", attachToWindow: false)
            defer { window.close() }
            XCTAssertNotNil(view.attachmentLayer(id: "bubble"))
            set(view, "capture", .bool(true))
            XCTAssertNil(view.attachmentLayer(id: "bubble"))
            XCTAssertNil(view.snapshot(id: "bubble"))
            view.structuralAnimation = duration
            set(view, "present", .bool(false))
            XCTAssertNil(view.attachmentLayer(id: "bubble"))
            view.runtime.set("capture", .bool(false))
            set(view, "present", .bool(true))
            XCTAssertNotNil(view.attachmentLayer(id: "bubble"))
            XCTAssertTrue(try XCTUnwrap(maskedLayer(view.content)).isGeometryFlipped)
        }
    }

    private func mount(_ window: ScaleWindow, _ view: LoomMacPageView) {
        window.orderFrontRegardless()
        view.setPlaybackActive(false)
        view.content.speed = 0
        view.content.timeOffset = 1000
        view.updateNow()
    }

    private func presentedBubble(_ view: LoomMacPageView) throws -> CALayer {
        if view.display.advance(to: view.content.timeOffset) { view.needsLayout = true }
        view.updateNow()
        let displayedOwner = try XCTUnwrap(maskedLayer(view.content))
        let displayedMask = try XCTUnwrap(displayedOwner.mask)
        let root = view.content
        XCTAssertTrue(displayedOwner.isGeometryFlipped)
        XCTAssertFalse(displayedMask.contentsAreFlipped())
        XCTAssertEqual(displayedMask.bounds.width, displayedOwner.bounds.width, accuracy: 0.01)
        XCTAssertEqual(displayedMask.bounds.height, displayedOwner.bounds.height, accuracy: 0.01)
        let maskCorners = signedCorners(displayedOwner, displayedMask, root)
        let ownerCorners = [displayedOwner.bounds.origin, CGPoint(x: displayedOwner.bounds.maxX, y: displayedOwner.bounds.maxY)]
            .map { displayedOwner.convert($0, to: root) }
        for (mask, owner) in zip(maskCorners, ownerCorners) {
            XCTAssertEqual(mask.x, owner.x, accuracy: 0.01)
            XCTAssertEqual(mask.y, owner.y, accuracy: 0.01)
        }
        return displayedOwner
    }

    func testMountedStructuralRemovalClearsOnlyTheRetiredDirectMask() throws {
        for (transition, duration) in [("grow|shrink", 0.0), ("fade", 0.0), ("", 0.2), ("", 0.0)] {
            let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2, retirementTransition: transition)
            defer { window.close() }
            mount(window, view)
            let owner = try presentedBubble(view)
            XCTAssertEqual(owner.bounds.width, 143, accuracy: 0.01)
            set(view, "width", .int(203))
            view.content.timeOffset += 0.24
            let beforeExit = try presentedBubble(view).bounds.width
            XCTAssertGreaterThan(beforeExit, 143)
            XCTAssertLessThan(beforeExit, 203)
            view.structuralAnimation = duration
            set(view, "present", .bool(false))
            XCTAssertNil(view.pageRect(id: "bubble"))
            view.content.timeOffset += 2
            if view.display.advance(to: view.content.timeOffset) { view.needsLayout = true }
            view.updateNow()
            XCTAssertNil(maskedLayer(view.content))
            set(view, "present", .bool(true))
            view.content.timeOffset += 2
            XCTAssertEqual(try presentedBubble(view).bounds.width, 203, accuracy: 0.01)
            XCTAssertNotNil(view.attachmentLayer(id: "ordinary"))
        }
    }

    func testMountedReplacementJoinsAnActiveOrdinaryOrDelayedResize() throws {
        for delay in [0.0, 0.2] {
            let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2, initialMask: .string("circle"))
            defer { window.close() }
            XCTAssertNil(maskedLayer(view.content))
            mount(window, view)

            view.runtime.set("delay", .double(delay))
            set(view, "width", .int(203))
            view.content.timeOffset += delay + 0.35
            if view.display.advance(to: view.content.timeOffset) { view.needsLayout = true }
            view.updateNow()
            XCTAssertEqual(try XCTUnwrap(view.attachmentLayers(id: "bubble").first).bounds.width, 57, accuracy: 0.01)

            let spec = maskSpec(caps: .string(slice), scale: .int(2))
            set(view, "spec", spec)
            let direct = try XCTUnwrap(try presentedBubble(view).mask)
            let expanding = try presentedBubble(view).bounds.width
            XCTAssertEqual(expanding, 143 + 60 * 0.35, accuracy: 0.01)
            XCTAssertGreaterThan(expanding, 143)
            XCTAssertLessThan(expanding, 203)

            set(view, "spec", .string("capsule"))
            view.content.timeOffset += 0.25
            if view.display.advance(to: view.content.timeOffset) { view.needsLayout = true }
            view.updateNow()
            let later = try XCTUnwrap(view.attachmentLayers(id: "bubble").first).bounds.width
            XCTAssertGreaterThan(later, expanding)
            XCTAssertLessThan(later, 203)

            set(view, "spec", spec)
            XCTAssertFalse(try presentedBubble(view).mask === direct)
            XCTAssertEqual(try presentedBubble(view).bounds.width, later, accuracy: 0.01)
            view.content.timeOffset += 0.25
            XCTAssertGreaterThan(try presentedBubble(view).bounds.width, later)
            view.content.timeOffset += 1
            XCTAssertEqual(try presentedBubble(view).bounds.width, 203, accuracy: 0.01)
        }
    }

    func testMountedMaskFollowsWidthAndHeightKeyframePhases() throws {
        let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2)
        defer { window.close() }
        mount(window, view)
        view.runtime.set("delay", .double(0.2))
        set(view, "sizeKeyframes", .bool(true))

        let phases: [(CFTimeInterval, CGSize)] = [
            (0, size), (0.1, size), (0.35, CGSize(width: 163, height: 67)),
            (0.25, CGSize(width: 183, height: 77)), (0.25, CGSize(width: 163, height: 67)), (0.3, size)
        ]
        for (elapsed, expected) in phases {
            view.content.timeOffset += elapsed
            let current = try presentedBubble(view).bounds.size
            XCTAssertEqual(current.width, expected.width, accuracy: 0.05)
            XCTAssertEqual(current.height, expected.height, accuracy: 0.05)
        }
    }

    func testMountedMaskTracksRegularAndDelayedOwnerResizeAcrossRetarget() throws {
        for delay in [0.0, 0.2] {
            let (window, view, _, _) = try fixture(assetScale: 2, windowScale: 2)
            defer { window.close() }
            mount(window, view)
            XCTAssertEqual(try presentedBubble(view).bounds.width, 143, accuracy: 0.01)

            view.runtime.set("delay", .double(delay))
            set(view, "width", .int(203))
            XCTAssertEqual(try presentedBubble(view).bounds.width, 143, accuracy: 0.01)
            view.content.timeOffset += delay + 0.35
            let expanding = try presentedBubble(view).bounds.width
            XCTAssertGreaterThan(expanding, 143)
            XCTAssertLessThan(expanding, 203)

            set(view, "width", .int(113))
            XCTAssertEqual(try presentedBubble(view).bounds.width, expanding, accuracy: 0.01)
            view.content.timeOffset += delay + 0.45
            let shrinking = try presentedBubble(view).bounds.width
            XCTAssertLessThan(shrinking, expanding)
            XCTAssertGreaterThan(shrinking, 113)

            set(view, "width", .int(193))
            XCTAssertEqual(try presentedBubble(view).bounds.width, shrinking, accuracy: 0.01)
            view.content.timeOffset += delay + 0.45
            let reopening = try presentedBubble(view).bounds.width
            XCTAssertGreaterThan(reopening, shrinking)
            XCTAssertLessThan(reopening, 193)
            view.content.timeOffset += 2
            XCTAssertEqual(try presentedBubble(view).bounds.width, 193, accuracy: 0.01)
        }
    }

}

import AppKit
import XCTest
import LoomCoreAnimationCA
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class SharedViewControl: LoomNativeControl {
    let view: NSView
    init(_ view: NSView) { self.view = view }
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

private final class PlaybackNative: LoomNativePlaybackControl {
    let view = NSView()
    let playsInBackgroundWindow: Bool
    let clipsToScrollViewport: Bool
    var playable: [Bool] = []
    init(background: Bool, clips: Bool = false) {
        playsInBackgroundWindow = background
        clipsToScrollViewport = clips
    }
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
    func setPlayable(_ playable: Bool) { self.playable.append(playable) }
}

private final class PlaybackLayer: LoomHostedLayer {
    let layer = CALayer()
    let playsInBackgroundWindow: Bool
    var playable: [Bool] = []
    init(background: Bool) { playsInBackgroundWindow = background }
    func update(_ element: LoomMediaSlot, size: CGSize, scale: CGFloat, space: CGColorSpace, theme: LoomTheme) {}
    var playsMedia: Bool { true }
    func setPlayable(_ playable: Bool) { self.playable.append(playable) }
}

private final class PolicyNative: LoomNativeControl {
    let view = NSView()
    let inner = NSView(frame: CGRect(x: 10, y: 10, width: 10, height: 10))
    var hitPolicy: LoomNativeHitPolicy
    init(_ policy: LoomNativeHitPolicy) {
        hitPolicy = policy
        view.addSubview(inner)
    }
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

private final class OverflowNative: LoomNativeControl {
    let view = NSView()
    let part = NSView(frame: CGRect(x: 15, y: 15, width: 10, height: 10))
    let drawsOutsideFrame: Bool
    let clipsToScrollViewport: Bool
    let hitPolicy: LoomNativeHitPolicy
    init(overflows: Bool, policy: LoomNativeHitPolicy, clips: Bool = false) {
        drawsOutsideFrame = overflows
        clipsToScrollViewport = clips
        hitPolicy = policy
        view.addSubview(part)
    }
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

private final class RecordingLayer: CALayer {
    var added: [(String, CAAnimation)] = []
    override func add(_ anim: CAAnimation, forKey key: String?) {
        added.append((key ?? "", anim))
        super.add(anim, forKey: key)
    }
}

private final class RecordingView: NSView {
    override func makeBackingLayer() -> CALayer { RecordingLayer() }
    var recorded: RecordingLayer? { layer as? RecordingLayer }
}

private final class FadingNative: LoomNativeControl {
    let view: NSView = RecordingView()
    var followsAncestorOpacity: Bool { true }
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

private final class MotionNative: LoomNativeControl {
    let view: NSView = RecordingView()
    var followsAncestorMotion: Bool { true }
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

private final class LayerHostingNative: LoomNativeControl {
    let view = NSView()
    let surface = CAMetalLayer()
    var hitPolicy: LoomNativeHitPolicy { .none }
    init() {
        view.layer = surface
        view.wantsLayer = true
    }
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

final class NativeHostingTests: LoomUITestCase {
    private func host(_ source: String, size: NSSize = NSSize(width: 300, height: 200), style: NSWindow.StyleMask = [.borderless], configure: (LoomMacPageView) -> Void) throws -> (LoomMacPageView, FlippedContainer) {
        let container = FlippedContainer(frame: NSRect(origin: .zero, size: size))
        let view = openPage(document: try Document(data: LoomCompiler.compile(source).encoded()), frame: container.bounds, trust: .app)
        configure(view)
        container.addSubview(view)
        keepWindow(container, style: style, deferred: true)
        view.updateNow()
        CATransaction.flush()
        return (view, container)
    }

    func testASharedNativeViewHandedToANewElementInOnePassStaysAttachedAtTheNewFrame() throws {
        let shared = NSView()
        var made = 0
        let (view, _) = try host(Self.fixture("native-media-changes-owner")) { view in
            view.media = { _, _ in
                made += 1
                return SharedViewControl(shared)
            }
        }
        XCTAssertTrue(shared.superview === view)
        XCTAssertEqual(shared.frame, CGRect(x: 10, y: 10, width: 40, height: 40))
        view.runtime.set("a", .bool(false))
        view.updateNow()
        CATransaction.flush()
        XCTAssertEqual(made, 2)
        XCTAssertTrue(shared.superview === view)
        XCTAssertEqual(shared.frame, CGRect(x: 100, y: 20, width: 80, height: 60))
        XCTAssertNil(shared.layer?.animation(forKey: "loom.exit"))
        XCTAssertTrue((shared.layer?.animationKeys() ?? []).allSatisfy { !$0.contains("exit") && !$0.contains("leave") }, "\(shared.layer?.animationKeys() ?? [])")
        view.runtime.set("a", .bool(true))
        view.updateNow()
        CATransaction.flush()
        XCTAssertTrue(shared.superview === view)
        XCTAssertEqual(shared.frame, CGRect(x: 10, y: 10, width: 40, height: 40))
    }

    func testOptedInPlaybackKeepsPlayingInAVisibleWindowThatIsNotKey() throws {
        LoomFrameClock.assumeVisible = true
        defer { LoomFrameClock.assumeVisible = false }
        var natives: [String: PlaybackNative] = [:]
        var layers: [String: PlaybackLayer] = [:]
        let (view, _) = try host("""
        HStack(spacing: 0) {
            Media("native:bg").frame(width: 40, height: 40)
            Media("native:fg").frame(width: 40, height: 40)
            Media("layer:bg").frame(width: 40, height: 40)
            Media("layer:fg").frame(width: 40, height: 40)
            Text("Ab").font(size: 12)
        }.frame(width: 300, height: 200)
        """, style: [.titled]) { view in
            view.media = { e, _ in
                guard e.image.hasPrefix("native:") else { return nil }
                let n = PlaybackNative(background: e.image.hasSuffix("bg"))
                natives[e.image] = n
                return n
            }
            view.hostedLayers = { e in
                guard e.image.hasPrefix("layer:") else { return nil }
                let l = PlaybackLayer(background: e.image.hasSuffix("bg"))
                layers[e.image] = l
                return l
            }
        }
        let window = try XCTUnwrap(view.window)
        XCTAssertFalse(window.isKeyWindow)
        XCTAssertTrue(window.canBecomeKey)
        view.refreshInlinePlayback()
        XCTAssertEqual(natives["native:bg"]?.playable.last, true)
        XCTAssertNotEqual(natives["native:fg"]?.playable.last, true)
        XCTAssertEqual(layers["layer:bg"]?.playable.last, true)
        XCTAssertNotEqual(layers["layer:fg"]?.playable.last, true)
        LoomFrameClock.assumeVisible = false
        view.refreshInlinePlayback()
        if !window.occlusionState.contains(.visible) {
            XCTAssertEqual(natives["native:bg"]?.playable.last, false)
            XCTAssertEqual(layers["layer:bg"]?.playable.last, false)
        }
    }

    private func mouse(_ type: NSEvent.EventType, _ view: LoomMacPageView, _ p: CGPoint) throws -> NSEvent {
        let window = try XCTUnwrap(view.window)
        return try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(p, to: nil), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: type == .mouseMoved ? 0 : 1, pressure: type == .leftMouseUp || type == .mouseMoved ? 0 : 1))
    }

    func testHitPoliciesLetClicksAndHoverReachTheDocumentUnderAHostedNative() throws {
        var controls: [String: PolicyNative] = [:]
        let (view, container) = try host(Self.fixture("native-hit-policies-let-clicks-and")) { view in
            view.media = { e, _ in
                let name = e.image
                let policy: LoomNativeHitPolicy = name == "none" || name == "over" || name == "through" ? .none : name == "subviews" ? .subviews : .view
                let control = PolicyNative(policy)
                controls[name] = control
                return control
            }
        }
        let through = try XCTUnwrap(controls["through"])
        XCTAssertTrue(through.view.superview != nil)
        XCTAssertIdentical(hit(container, CGPoint(x: 15, y: 15)), view)
        XCTAssertIdentical(hit(container, CGPoint(x: 25, y: 25)), view)
        XCTAssertIdentical(hit(container, CGPoint(x: 65, y: 15)), view)
        XCTAssertIdentical(hit(container, CGPoint(x: 115, y: 15)), view)
        XCTAssertIdentical(hit(container, CGPoint(x: 125, y: 35)), controls["subviews"]?.inner)
        XCTAssertIdentical(hit(container, CGPoint(x: 165, y: 15)), controls["view"]?.view)
        XCTAssertIdentical(hit(container, CGPoint(x: 175, y: 35)), controls["view"]?.inner)
        var pair = [try XCTUnwrap(controls["over"]), try XCTUnwrap(controls["under"])]
        pair.sort { view.subviews.firstIndex(of: $0.view)! > view.subviews.firstIndex(of: $1.view)! }
        pair[0].hitPolicy = .none
        pair[1].hitPolicy = .view
        XCTAssertIdentical(hit(container, CGPoint(x: 215, y: 15)), pair[1].view)
        view.mouseDown(with: try mouse(.leftMouseDown, view, CGPoint(x: 25, y: 25)))
        view.mouseUp(with: try mouse(.leftMouseUp, view, CGPoint(x: 25, y: 25)))
        XCTAssertEqual(view.runtime.value(of: "taps")?.asInt, 1)
        view.mouseMoved(with: try mouse(.mouseMoved, view, CGPoint(x: 25, y: 25)))
        XCTAssertEqual(view.runtime.value(of: "over")?.asInt, 1)
        view.mouseMoved(with: try mouse(.mouseMoved, view, CGPoint(x: 280, y: 180)))
        XCTAssertEqual(view.runtime.value(of: "over")?.asInt, 0)
    }

    func testAnOverflowingNativeIsMaskedByItsClippedAncestorAndOnlyItsPartTakesClicks() throws {
        var made: [String: OverflowNative] = [:]
        let (view, container) = try host(Self.fixture("native-an-overflowing-native-is-masked")) { view in
            view.media = { e, _ in
                let control = OverflowNative(overflows: e.image == "diamond", policy: e.image == "diamond" ? .subviews : .view)
                made[e.image] = control
                return control
            }
        }
        let diamond = try XCTUnwrap(made["diamond"])
        let plain = try XCTUnwrap(made["plain"])
        XCTAssertNil(plain.view.layer?.mask)
        let mask = try XCTUnwrap(diamond.view.layer?.mask as? CAShapeLayer)
        XCTAssertEqual(mask.name, LoomNativeFollow.clipMaskName)
        let card = try XCTUnwrap(view.attachmentLayer(id: "card"))
        let cardRect = card.convert(card.bounds, to: view.layer)
        let frame = diamond.view.frame
        if #available(macOS 10.15, *) {
            let shape = try XCTUnwrap(mask.sublayers?.first { $0.name == HostedClipPlan.continuousClipName })
            XCTAssertEqual(shape.cornerCurve, .continuous)
            XCTAssertEqual(shape.cornerRadius, 20)
            XCTAssertEqual(shape.frame.size, cardRect.size)
            XCTAssertEqual(shape.frame.minX, cardRect.minX - frame.minX, accuracy: 0.5)
            XCTAssertNil(mask.path)
        } else {
            XCTAssertNotNil(mask.path)
        }
        let partCenter = CGPoint(x: frame.midX, y: frame.midY)
        XCTAssertIdentical(hit(container, partCenter), diamond.part)
        XCTAssertIdentical(hit(container, CGPoint(x: frame.minX + 3, y: frame.minY + 3)), view)
        view.mouseDown(with: try mouse(.leftMouseDown, view, CGPoint(x: frame.minX + 3, y: frame.minY + 3)))
        view.mouseUp(with: try mouse(.leftMouseUp, view, CGPoint(x: frame.minX + 3, y: frame.minY + 3)))
        XCTAssertEqual(view.runtime.value(of: "taps")?.asInt, 1)
    }

    func testANativeInsideItsFrameKeepsTheCircularCornerPathUnderAContinuousClip() throws {
        var made: OverflowNative?
        _ = try host("""
        VStack {
            ZStack {
                Media("page").frame(width: 200, height: 120)
            }.frame(width: 200, height: 120).cornerRadius(20, curve: "continuous").clip()
        }.frame(width: 300, height: 200)
        """) { view in
            view.media = { _, _ in
                let control = OverflowNative(overflows: false, policy: .view)
                made = control
                return control
            }
        }
        let native = try XCTUnwrap(made)
        let mask = try XCTUnwrap(native.view.layer?.mask as? CAShapeLayer)
        XCTAssertEqual(mask.name, LoomNativeFollow.clipMaskName)
        XCTAssertNil(mask.sublayers?.first { $0.name == HostedClipPlan.continuousClipName })
        let path = try XCTUnwrap(mask.path)
        XCTAssertEqual(path.boundingBox, CGRect(x: 0, y: 0, width: 200, height: 120))
        XCTAssertTrue(path.contains(CGPoint(x: 20 - 20 * cos(.pi / 4) + 0.5, y: 20 - 20 * sin(.pi / 4) + 0.5)))
        XCTAssertFalse(path.contains(CGPoint(x: 20 - 20 * cos(.pi / 4) - 0.5, y: 20 - 20 * sin(.pi / 4) - 0.5)))
    }

    private func horizontalTiles(clips: Bool) throws -> ([OverflowNative], FlippedContainer) {
        var made: [OverflowNative] = []
        let (_, container) = try host("""
        ZStack(alignment: .topLeading) {
            ScrollView(.horizontal) {
                HList(spacing: 0) {
                    for i in [0, 1, 2, 3] key i { Media("tile").frame(width: 80, height: 60) }
                }
            }.frame(width: 200, height: 60).margin(leading: 20, top: 20)
        }.frame(width: 300, height: 200)
        """) { view in
            view.media = { _, _ in
                let control = OverflowNative(overflows: false, policy: .view, clips: clips)
                made.append(control)
                return control
            }
        }
        let tiles = made.filter { $0.view.superview != nil }.sorted { $0.view.frame.minX < $1.view.frame.minX }
        XCTAssertGreaterThanOrEqual(tiles.count, 3)
        XCTAssertEqual(tiles[2].view.frame.minX, 180, accuracy: 0.5)
        XCTAssertIdentical(hit(container, CGPoint(x: 190, y: 50)), tiles[2].view)
        return (tiles, container)
    }

    func testADefaultNativeInAHorizontalScrollIsNotClippedToItsViewportAndKeepsItsClicks() throws {
        let (tiles, container) = try horizontalTiles(clips: false)
        XCTAssertTrue(tiles.allSatisfy { $0.view.layer?.mask == nil }, "without clipsToScrollViewport no native gets a viewport mask")
        XCTAssertIdentical(hit(container, CGPoint(x: 240, y: 50)), tiles[2].view, "the part past the viewport keeps its clicks as before")
    }

    func testAnOptedInNativeIsClippedToItsHorizontalScrollViewportAndTakesNoClicksOutsideIt() throws {
        let (tiles, container) = try horizontalTiles(clips: true)
        XCTAssertNil(tiles[0].view.layer?.mask)
        XCTAssertNil(tiles[1].view.layer?.mask)
        let cut = tiles[2]
        let mask = try XCTUnwrap(cut.view.layer?.mask as? CAShapeLayer)
        let path = try XCTUnwrap(mask.path)
        XCTAssertEqual(path.boundingBox.intersection(CGRect(origin: .zero, size: cut.view.frame.size)).width, 40, accuracy: 0.5)
        XCTAssertFalse(hit(container, CGPoint(x: 240, y: 50)) === cut.view)
    }

    func testAReleasedNativeViewIsNeverTouchedAgainByItsLoomView() throws {
        let overlay = FlippedContainer(frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        var made: [SharedViewControl] = []
        var released: NSView?
        weak var weakView: LoomMacPageView?
        try autoreleasepool {
            let (view, container) = try host(Self.fixture("native-a-released-native-view-is")) { view in
                view.media = { _, _ in
                    let control = SharedViewControl(NSView())
                    made.append(control)
                    return control
                }
            }
            weakView = view
            container.addSubview(overlay)
            XCTAssertEqual(made.count, 1)
            let native = try XCTUnwrap(view.releaseNative(id: "diamond"))
            released = native
            XCTAssertIdentical(native, made[0].view)
            XCTAssertNil(view.releaseNative(id: "diamond"))
            overlay.addSubview(native)
            native.frame = CGRect(x: 200, y: 100, width: 50, height: 50)
            native.wantsLayer = true
            native.layer?.opacity = 0.75
            view.runtime.set("x", .int(40))
            view.updateNow()
            CATransaction.flush()
            XCTAssertEqual(made.count, 1, "the released element stays empty")
            XCTAssertNil(view.nativeView(id: "diamond"))
            view.runtime.set("shown", .bool(false))
            view.updateNow()
            CATransaction.flush()
            view.update(context: LoomUIContext(theme: .light, localize: { $0 }))
            view.updateNow()
            XCTAssertIdentical(native.superview, overlay)
            XCTAssertEqual(native.frame, CGRect(x: 200, y: 100, width: 50, height: 50))
            XCTAssertEqual(native.layer?.opacity, 0.75)
            XCTAssertTrue((native.layer?.animationKeys() ?? []).isEmpty)
            XCTAssertNil(native.layer?.mask)
            XCTAssertFalse(native.isHidden)
            view.runtime.set("shown", .bool(true))
            view.updateNow()
            XCTAssertEqual(made.count, 2, "a new element gets a fresh control")
            XCTAssertIdentical(native.superview, overlay)
            view.removeFromSuperview()
            windows.forEach { $0.contentView = nil }
        }
        let end = Date().addingTimeInterval(2)
        while Date() < end, weakView != nil { RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        let native = try XCTUnwrap(released)
        XCTAssertIdentical(native.superview, overlay)
        XCTAssertEqual(native.frame, CGRect(x: 200, y: 100, width: 50, height: 50))
        XCTAssertEqual(native.layer?.opacity, 0.75)
    }

    private func opacityMirror(_ layer: CALayer?) -> CAPropertyAnimation? {
        let added = (layer as? RecordingLayer)?.added ?? (layer?.animationKeys() ?? []).compactMap { key in layer?.animation(forKey: key).map { (key, $0) } }
        for (key, animation) in added.reversed() where key.hasPrefix(LoomNativeFollow.keyPrefix) {
            if let a = animation as? CAPropertyAnimation, a.keyPath == "opacity" { return a }
            if let g = animation as? CAAnimationGroup, let a = g.animations?.first(where: { ($0 as? CAPropertyAnimation)?.keyPath == "opacity" }) as? CAPropertyAnimation { return a }
        }
        return nil
    }

    private func fadeView(_ body: String) throws -> (LoomMacPageView, FadingNative) {
        var made: FadingNative?
        let (view, _) = try host("""
        state o = 1
        state m = 1
        on fade(to, animated) { if animated { withAnimation(0.15) { o = to } } else { o = to } }
        on fadeMedia(to, animated) { if animated { withAnimation(0.15) { m = to } } else { m = to } }
        \(body)
        """) { view in
            view.structuralAnimation = 0.2
            view.media = { _, _ in
                let control = FadingNative()
                made = control
                return control
            }
        }
        return (view, try XCTUnwrap(made))
    }

    private func checkFade(_ body: String, handler: String, scrolls: Bool = false, checksMirror: Bool = true, file: StaticString = #filePath, line: UInt = #line) throws {
        let (view, native) = try fadeView(body)
        let target = { scrolls ? (native.view.superview?.superview?.layer ?? native.view.layer) : native.view.layer }
        func shown() -> Float { (native.view.layer?.opacity ?? 1) * (scrolls ? (native.view.superview?.superview?.layer?.opacity ?? 1) : 1) }
        XCTAssertEqual(shown(), 1, accuracy: 0.001, file: file, line: line)
        XCTAssertTrue(view.handle(handler, [.double(0.5), .bool(false)]), file: file, line: line)
        view.updateNow()
        XCTAssertEqual(shown(), 0.5, accuracy: 0.001, "a static opacity change after creation reaches the native", file: file, line: line)
        XCTAssertTrue(view.handle(handler, [.double(0), .bool(true)]), file: file, line: line)
        let early = opacityMirror(target())
        view.updateNow()
        XCTAssertEqual(shown(), 0, accuracy: 0.001, "the animated change ends at the new opacity", file: file, line: line)
        let mirror = early ?? opacityMirror(target()) ?? opacityMirror(native.view.layer)
        if checksMirror { XCTAssertNotNil(mirror, "the animated change runs on the native with the document's curve", file: file, line: line) }
        if let basic = mirror as? CABasicAnimation {
            XCTAssertEqual(basic.duration, 0.15, accuracy: 0.001, file: file, line: line)
            XCTAssertEqual((basic.fromValue as? NSNumber)?.floatValue ?? -1, 0.5, accuracy: 0.001, file: file, line: line)
        }
        XCTAssertTrue(view.handle(handler, [.double(1), .bool(false)]), file: file, line: line)
        view.updateNow()
        XCTAssertEqual(shown(), 1, accuracy: 0.001, file: file, line: line)
    }

    func testDocumentOpacityOfAnAncestorFadesAHostedNative() throws {
        try checkFade("""
        ZStack(alignment: .topLeading) {
            ZStack { Media("d").frame(width: 40, height: 40) }.frame(width: 60, height: 60).opacity(o)
        }.frame(width: 300, height: 200)
        """, handler: "fade")
    }

    func testDocumentOpacityOfTheMediaItselfFadesTheHostedNative() throws {
        try checkFade("""
        ZStack(alignment: .topLeading) {
            Media("d").frame(width: 40, height: 40).opacity(m)
        }.frame(width: 300, height: 200)
        """, handler: "fadeMedia")
    }

    func testDocumentOpacityOfAScreenFadesANativeInsideAScrolledContainer() throws {
        try checkFade("""
        VStack(spacing: 0) {
            ScrollView {
                VStack(spacing: 0) {
                    Media("d").frame(width: 40, height: 40)
                    Rect().frame(width: 10, height: 600)
                }
            }.fillWidth().fillHeight()
        }.frame(width: 300, height: 200).opacity(o)
        """, handler: "fade", scrolls: true, checksMirror: false)
    }

    func testANativeFollowsAncestorRotationAndBlurKeyframesAboutItsCentre() throws {
        var made: MotionNative?
        let (view, _) = try host("""
        state run = 0
        on pulse() { run += 1 }
        ZStack(alignment: .topLeading) {
            ZStack { Media("d").frame(width: 60, height: 40) }.frame(width: 60, height: 40)
                .keyframes(scale: run > 0 ? [1, 1.2, 1] : [], rotation: run > 0 ? [0, 12, 0] : [], blur: run > 0 ? [0, 4, 0] : [], duration: 0.42, curve: "easeInOut")
                .margin(leading: 50, top: 30)
        }.frame(width: 300, height: 200)
        """) { view in
            view.media = { _, _ in
                let control = MotionNative()
                made = control
                return control
            }
        }
        let native = try XCTUnwrap(made)
        let layer = try XCTUnwrap(native.view.layer)
        XCTAssertTrue(view.handle("pulse"))
        view.updateNow()
        let follows = ((layer as? RecordingLayer)?.added ?? []).filter { $0.0.hasPrefix(LoomNativeFollow.keyPrefix) }.map(\.1)
        func leaf(_ a: CAAnimation) -> CAPropertyAnimation? { (a as? CAAnimationGroup)?.animations?.first as? CAPropertyAnimation ?? a as? CAPropertyAnimation }
        let rotation = try XCTUnwrap(follows.compactMap(leaf).first { a in
            guard a.keyPath == "transform", let k = a as? CAKeyframeAnimation, let values = k.values as? [NSValue] else { return false }
            return values.contains { abs(atan2($0.caTransform3DValue.m12, $0.caTransform3DValue.m11)) > 0.1 }
        } as? CAKeyframeAnimation)
        XCTAssertTrue(rotation.isAdditive)
        XCTAssertEqual(rotation.duration, 0.42, accuracy: 0.001)
        let values = try XCTUnwrap(rotation.values as? [NSValue]).map { $0.caTransform3DValue }
        XCTAssertGreaterThan(values.count, 8)
        let peak = values.map { abs(atan2($0.m12, $0.m11)) }.max() ?? 0
        XCTAssertEqual(Double(peak), 12 * .pi / 180, accuracy: 0.01)
        let size = native.view.bounds.size
        let anchor = CGPoint(x: layer.anchorPoint.x * size.width, y: layer.anchorPoint.y * size.height)
        for m in values {
            let c = CGPoint(x: size.width / 2 - anchor.x, y: size.height / 2 - anchor.y)
            let x = c.x * m.m11 + c.y * m.m21 + m.m41
            let y = c.x * m.m12 + c.y * m.m22 + m.m42
            XCTAssertEqual(x, c.x, accuracy: 0.5)
            XCTAssertEqual(y, c.y, accuracy: 0.5)
        }
        let blur = try XCTUnwrap(follows.compactMap(leaf).first { $0.keyPath == LoomBlur.keyPath } as? CAKeyframeAnimation)
        XCTAssertEqual((blur.values as? [NSNumber])?.map(\.doubleValue), [0, 4, 0])
        XCTAssertTrue(layer.filters?.contains { ($0 as? NSObject)?.value(forKey: "name") as? String == "gaussianBlur" } ?? false)
    }

    func testALayerHostingSurfaceIsAttachedWithAWindowAndAVisibleRectWithoutAFeatureContainer() throws {
        var made: [String: LayerHostingNative] = [:]
        let (view, container) = try host(Self.fixture("native-a-layer-hosting-surface-is")) { view in
            view.media = { e, _ in
                let control = LayerHostingNative()
                made[e.image] = control
                return control
            }
        }
        let a = try XCTUnwrap(made["surface:a"])
        XCTAssertNotNil(a.view.window)
        XCTAssertIdentical(a.view.superview, view)
        XCTAssertIdentical(a.view.layer, a.surface, "the engine never swaps a layer-hosting view's layer")
        XCTAssertTrue(a.view.subviews.isEmpty, "the engine never adds subviews to a hosted view")
        XCTAssertFalse(a.view.visibleRect.isEmpty)
        XCTAssertEqual(a.view.frame.size, CGSize(width: 80, height: 60))
        XCTAssertIdentical(hit(container, CGPoint(x: 40, y: 70)), view)
        view.mouseDown(with: try mouse(.leftMouseDown, view, CGPoint(x: 40, y: 70)))
        view.mouseUp(with: try mouse(.leftMouseUp, view, CGPoint(x: 40, y: 70)))
        XCTAssertEqual(view.runtime.value(of: "picked")?.asString, "a")
    }
}

final class NativeFollowTests: VisibleWindowTestCase {
    private func makeView(_ source: String, followsOpacity: Bool = true, followsMotion: Bool = true) throws -> LoomMacPageView {
        let view = try hostedPage(source, configure: { $0.setFrameSize(CGSize(width: 300, height: 400)) }) { _, _ in
            EmptyControl(layerBacked: true, followsOpacity: followsOpacity, followsMotion: followsMotion)
        }
        CATransaction.flush()
        return view
    }

    private func mirrors(_ layer: CALayer?) -> [String: CAAnimation] {
        var found: [String: CAAnimation] = [:]
        for key in layer?.animationKeys() ?? [] where key.hasPrefix(LoomNativeFollow.keyPrefix) || key.hasPrefix("loom.slot.") {
            if let animation = layer?.animation(forKey: key) { found[key] = animation }
        }
        return found
    }

    private func single(_ layer: CALayer?) throws -> CAPropertyAnimation {
        let all = mirrors(layer)
        XCTAssertEqual(all.count, 1, "\(all.keys)")
        return try XCTUnwrap(all.values.first as? CAPropertyAnimation)
    }

    func testRowKeyframesAreMirroredOntoTheHostedNativesIncludingOnesCreatedLater() throws {
        let view = try makeView(Self.fixture("media-slot-row-keyframes"))
        XCTAssertTrue(natives(view).allSatisfy { mirrors($0.layer).isEmpty })
        view.runtime.set("show", .bool(true))
        set(view, "rows", .list([1, 2, 3, 4].map { .int($0) }))
        let all = natives(view)
        XCTAssertEqual(all.count, 4)
        for native in all {
            let opacity = try XCTUnwrap(mirrors(native.layer).values.compactMap { $0 as? CAPropertyAnimation }.first { $0.keyPath == "opacity" })
            XCTAssertEqual(opacity.keyPath, "opacity")
            XCTAssertFalse(opacity.isAdditive)
            XCTAssertNil(opacity.delegate)
            let offset = try XCTUnwrap(native.layer?.animation(forKey: "loom.slot.transform") as? CAKeyframeAnimation)
            let values = try XCTUnwrap(offset.values as? [NSValue]).map { $0.caTransform3DValue.m42 }
            XCTAssertEqual(abs(try XCTUnwrap(values.first)), 12, accuracy: 0.001)
            XCTAssertEqual(values.last, 0)
        }
        set(view, "show", .bool(false))
        XCTAssertTrue(natives(view).allSatisfy { mirrors($0.layer).isEmpty })
    }

    func testKeyframesWithSinceKeepTheirAbsoluteStartOnTheNative() throws {
        let view = try makeView(Self.fixture("media-slot-absolute-time"))
        let start = CACurrentMediaTime()
        set(view, "at", .double(start))
        for native in natives(view) {
            let opacity = try single(native.layer)
            XCTAssertEqual(opacity.beginTime, native.layer?.convertTime(start, from: nil) ?? -1, accuracy: 0.001)
            XCTAssertEqual(opacity.fillMode, .backwards)
        }
    }

    func testStaticOpacityOfTheNativeAndItsAncestorsScalesTheMirroredOpacityAndIsAppliedToTheView() throws {
        let view = try makeView(Self.fixture("media-slot-parent-opacity"))
        let native = try XCTUnwrap(natives(view).first)
        XCTAssertEqual(native.layer?.opacity, 0.5)
        set(view, "show", .bool(true))
        let keyframes = try XCTUnwrap(try single(native.layer) as? CAKeyframeAnimation)
        XCTAssertEqual((keyframes.values as? [NSNumber])?.map { $0.floatValue }, [0, 0.5])
        XCTAssertEqual(native.layer?.opacity, 0.5)
    }

    func testAppearanceReloadDoesNotReplayHostedPaneEntrance() throws {
        let view = try makeView(#"Media("pane").frame(height: 40).fillWidth()"#)
        let next = try LoomCompiler.compile(#"""
        VStack(spacing: 0) {
            Media("pane").frame(height: 40).fillWidth()
        }.fillWidth().keyframes(opacity: [0, 1], duration: 0.4).id("container")
        """#)
        LoomMacPageView.replaceAppearance { view.reload(context: LoomUIContext(theme: .dark, localize: { $0 }), document: next) }
        let native = try XCTUnwrap(natives(view).first)
        XCTAssertTrue(mirrors(native.layer).isEmpty)
        XCTAssertNil((view.attachmentLayer(id: "container"))?.animation(forKey: "opacity"))
    }

    func testRepeatingOpacityKeyframesOfTheMediaItselfAreMirroredUntilTheyStop() throws {
        let view = try makeView(Self.fixture("media-slot-repeat"), followsMotion: false)
        let native = try XCTUnwrap(natives(view).first)
        XCTAssertTrue(mirrors(native.layer).isEmpty)
        set(view, "pulse", .bool(true))
        let source = try XCTUnwrap(view.attachmentLayer(id: "m"))
        let drawn = try XCTUnwrap(source.animationKeys()?.compactMap { source.animation(forKey: $0) as? CAKeyframeAnimation }.first { $0.keyPath == "opacity" })
        let keyframes = try XCTUnwrap(try single(native.layer) as? CAKeyframeAnimation)
        XCTAssertEqual(keyframes.keyPath, "opacity")
        let pressed = try XCTUnwrap(keyframes.values as? [NSNumber])
        let times = try XCTUnwrap(keyframes.keyTimes)
        XCTAssertEqual(times.count, pressed.count)
        XCTAssertEqual(pressed.first?.floatValue, 1)
        XCTAssertEqual(pressed.last?.floatValue, 0.2)
        let curve = LoomTimingCurve(.named("easeOut"))
        for (time, sample) in zip(times, pressed) {
            XCTAssertEqual(sample.doubleValue, 1 - 0.8 * curve.value(at: time.doubleValue), accuracy: 0.001)
        }
        XCTAssertEqual(keyframes.duration, 2.0, accuracy: 0.001)
        XCTAssertEqual(keyframes.repeatCount, drawn.repeatCount)
        XCTAssertGreaterThan(keyframes.repeatCount, 1)
        XCTAssertTrue(keyframes.autoreverses)
        XCTAssertEqual(drawn.timingFunctions?.count, 1)
        set(view, "pulse", .bool(false))
        XCTAssertTrue(mirrors(native.layer).isEmpty)
    }

    func testRepeatingOpacityKeyframesOfAnAncestorStayOnTheDrawnLayers() throws {
        let view = try makeView(#"""
        state pulse = false
        VStack(spacing: 0) {
            Media("a").frame(width: 50, height: 50).id("m")
        }.fillWidth().keyframes(opacity: pulse ? [1, 0.2] : [], duration: 2.0, repeat: 1000, autoreverse: true).id("row")
        """#, followsMotion: false)
        let native = try XCTUnwrap(natives(view).first)
        set(view, "pulse", .bool(true))
        XCTAssertTrue(mirrors(native.layer).isEmpty)
    }

    func testNativesInAMediaContainerAppearAndLeaveWithTheirOwnerTransition() throws {
        let view = try makeView(Self.fixture("native-row-owner-transition"))
        let before = natives(view)
        XCTAssertEqual(before.count, 2)
        XCTAssertTrue(before.allSatisfy { $0.layer?.animation(forKey: "loom.appearOpacity") == nil })
        set(view, "rows", .list([1, 2, 3].map { .int($0) }))
        let added = natives(view).filter { v in !before.contains { $0 === v } }
        XCTAssertEqual(added.count, 1)
        XCTAssertNotNil(added.first?.layer?.animation(forKey: "loom.appearOpacity"))
        set(view, "rows", .list([1, 3].map { .int($0) }))
        let leaving = try XCTUnwrap(before.last)
        XCTAssertNotNil(leaving.superview)
        XCTAssertNotNil(leaving.layer?.animation(forKey: "loom.retire"))
        let deadline = Date().addingTimeInterval(5)
        while leaving.superview != nil && Date() < deadline {
            RunLoop.current.run(until: Date().addingTimeInterval(0.01))
        }
        XCTAssertNil(leaving.superview)
    }

    func testScaleKeyframesPivotOnTheAncestorCentre() throws {
        let view = try makeView(Self.fixture("media-slot-pivot"))
        set(view, "show", .bool(true))
        let native = try XCTUnwrap(natives(view).first)
        let keyframes = try XCTUnwrap(try single(native.layer) as? CAKeyframeAnimation)
        XCTAssertEqual(keyframes.keyPath, "transform")
        XCTAssertFalse(keyframes.isAdditive)
        let first = try XCTUnwrap((keyframes.values?.first as? NSValue)?.caTransform3DValue)
        XCTAssertEqual(first.m11, 0.5, accuracy: 0.001)
        let row = try XCTUnwrap(view.attachmentLayer(id: "row"))
        let layer = try XCTUnwrap(native.layer)
        let space = try XCTUnwrap(layer.superlayer)
        let centre = space.convert(row.position, from: row.superlayer)
        let pivot = CGPoint(x: centre.x - layer.position.x, y: centre.y - layer.position.y)
        XCTAssertEqual(first.m41, (1 - 0.5) * pivot.x, accuracy: 0.01)
        XCTAssertEqual(first.m42, (1 - 0.5) * pivot.y, accuracy: 0.01)
    }

    func testAnAncestorAppearIsDrivenOnlyByTheNativeAppear() throws {
        let view = try makeView(#"""
        state show = false
        ZStack(alignment: .topLeading) {
            if show {
                VStack(spacing: 0) { Media("a").frame(height: 50).fillWidth().id("m") }
                    .fillWidth().transition("springGrow@0.1|fade").animation(duration: 0.4).id("owner")
            }
        }
        """#)
        set(view, "show", .bool(true))
        let native = try XCTUnwrap(natives(view).first)
        XCTAssertNotNil(native.layer?.animation(forKey: "loom.appear"))
        XCTAssertTrue(mirrors(native.layer).isEmpty)
    }

    func testFollowedOpacityIsResetWhenAViewLeavesAndIsNotAppliedWithoutTheFlag() throws {
        let source = try Self.fixture("native-row-opacity-reset")
        let view = try makeView(source)
        set(view, "dim", .bool(true))
        let leaving = try XCTUnwrap(natives(view).last)
        XCTAssertEqual(leaving.layer?.opacity ?? 0, 0.5, accuracy: 0.0001)
        set(view, "rows", .list([.int(1)]))
        XCTAssertEqual(leaving.layer?.opacity, 1)
        let plain = try makeView(source, followsOpacity: false)
        set(plain, "dim", .bool(true))
        XCTAssertTrue(natives(plain).allSatisfy { $0.layer?.opacity == 1 })
    }

    func testNestedOpacityTracksMultiplyAtEverySample() throws {
        let view = try makeView(#"""
        state show = false
        VStack(spacing: 0) {
            VStack(spacing: 0) { Media("a").frame(height: 50).fillWidth().id("m") }
                .fillWidth().keyframes(opacity: show ? [0, 1] : [], duration: 0.4, curve: "linear").id("inner")
        }.fillWidth().keyframes(opacity: show ? [1, 0.5] : [], duration: 0.4, curve: "linear").id("outer")
        """#)
        set(view, "show", .bool(true))
        let native = try XCTUnwrap(natives(view).first)
        let opacity = try XCTUnwrap(try single(native.layer) as? CAKeyframeAnimation)
        let samples = try XCTUnwrap(opacity.values as? [NSNumber])
        let times = try XCTUnwrap(opacity.keyTimes)
        XCTAssertEqual(samples.first?.floatValue, 0)
        XCTAssertEqual(samples.last?.floatValue, 0.5)
        XCTAssertEqual(samples.count, times.count)
        for (sample, time) in zip(samples, times) {
            let progress = time.doubleValue
            XCTAssertEqual(sample.doubleValue, progress * (1 - progress / 2), accuracy: 0.000001)
        }
        XCTAssertEqual(native.layer?.opacity, 1)
    }

    func testANativeKeepsItsOwnKeyframesWhileAnAnimatedUpdateGlidesItsFrame() throws {
        let source = #"""
        state shift = 50
        state run = 0
        VStack(spacing: 0) {
            Media("a").frame(width: 50, height: 50).offset(x: shift).keyframes(y: run > 0 ? [-80, 0] : nil, duration: 3, restart: run).id("m")
            if run > 0 { Text("new") }
        }.fillWidth()
        """#
        let view = try makeView(source)
        view.structuralAnimation = 0.2
        let native = try XCTUnwrap(view.nativeView(id: "m"))
        view.runtime.set("shift", .int(0))
        set(view, "run", .int(1))
        func tracks() -> [String] { (native.layer?.animationKeys() ?? []).filter { $0 == "loom.slot.transform" } }
        let during = tracks()
        let end = Date(timeIntervalSinceNow: 0.6)
        while Date() < end {
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.02))
            view.updateNow()
        }
        XCTAssertFalse(during.isEmpty, "while the frame glides")
        XCTAssertFalse(tracks().isEmpty, "after the frame has landed")
    }

    func testPlainScrollingAndRecyclingWalksNothing() throws {
        let view = try makeView(Self.fixture("media-slot-recycling"))
        set(view, "rows", .list((1...60).map { .int($0) }))
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertTrue(view.slots.mounts.values.allSatisfy { $0.tracks.isEmpty })
        for offset in stride(from: 0, through: scroll.maxScrollOffset, by: 400) {
            view.scroll(scroll, by: CGFloat(offset) - scroll.scrollOffset.y)
        }
        for offset in stride(from: scroll.maxScrollOffset, through: 0, by: -400) {
            view.scroll(scroll, by: CGFloat(offset) - scroll.scrollOffset.y)
        }
        XCTAssertGreaterThan(natives(view).count, 0)
        XCTAssertTrue(view.slots.mounts.values.allSatisfy { $0.tracks.isEmpty })
    }

    func testNativesThatDoNotOptInKeepTheirPlaceAndSizeUnderKeyframes() throws {
        let isMoved = { (view: LoomPlatformView) in (LoomSlotTrack.trackKeys + ["position"]).contains { view.layer?.animation(forKey: $0) != nil } }
        for own in [".offset(x: 5, y: 5)", ".scale(2)"] {
            let media = { (id: String) in "Media(\"\(id)\").id(\"\(id)\").frame(width: 20, height: 20)\(own).transition(\"fade|fade\")" }
            let view = try makeView("state show = false; ZStack { \(media("a")); if show { \(media("b")) } }.keyframes(x: show ? [0, 60] : [], duration: 2)", followsOpacity: false, followsMotion: false)
            let rest = try XCTUnwrap(natives(view).first).frame
            set(view, "show", .bool(true))
            XCTAssertEqual(natives(view).map(\.frame), [rest, rest], own)
            XCTAssertFalse(natives(view).contains(where: isMoved), own)
            view.media = { element, _ in EmptyControl(followsMotion: element.image == "a") }
            view.updateNow()
            XCTAssertEqual(natives(view).filter(isMoved).count, 1, own)
            view.media = { _, _ in EmptyControl() }
            view.updateNow()
            XCTAssertTrue(natives(view).allSatisfy { $0.frame == rest && !isMoved($0) }, own)
        }
    }

    func testNativesThatDoNotFollowMotionKeepTheOpacityAroundThem() throws {
        let view = try makeView("ZStack { Media(\"a\").id(\"a\") }.pressScale(0.9).onTap { }.opacity(0.5)", followsMotion: false)
        view.media = { _, _ in EmptyControl(followsOpacity: true, followsMotion: true) }
        view.updateNow()
        XCTAssertEqual(natives(view).map { $0.layer?.opacity }, [0.5])
    }

    func testMotionOnlyControlsFollowTranslationButNotOpacity() throws {
        let view = try makeView(#"""
        state show = false
        VStack(spacing: 0) { Media("a").frame(height: 50).fillWidth().id("m") }
            .fillWidth().keyframes(opacity: show ? [0, 1] : [], y: show ? [12, 0] : [], duration: 0.4, curve: "linear").id("row")
        """#, followsOpacity: false)
        set(view, "show", .bool(true))
        let native = try XCTUnwrap(natives(view).first)
        let kinds = mirrors(native.layer).values.compactMap { ($0 as? CAPropertyAnimation)?.keyPath }
        XCTAssertEqual(kinds, ["transform"])
    }

    func testTheHubDeactivatesWhenTheLastNativeLeavesWithoutWork() throws {
        let view = try makeView(#"""
        state rows = [1]
        ScrollView { List(spacing: 0) { for r in rows key r { Media("row:\(r)").frame(height: 50).fillWidth().id("m\(r)") } } }
        """#)
        XCTAssertFalse(view.slots.mounts.isEmpty)
        set(view, "rows", .list([]))
        XCTAssertTrue(natives(view).isEmpty)
        XCTAssertTrue(view.slots.mounts.isEmpty)
        XCTAssertTrue(view.placed.isEmpty)
    }
}

#if DEBUG || LOOM_TEST_CLOCK
import Metal
import QuartzCore

@MainActor public final class LoomTestAnimationClock {
    private weak var view: LoomView?
    public let framesPerSecond: Int
    public private(set) var frame = 0
    public var time: Double { Double(frame) / Double(framesPerSecond) }

    public init?(view: LoomView, framesPerSecond: Int) {
        guard (1...240).contains(framesPerSecond), !view.committed else { return nil }
        self.view = view
        self.framesPerSecond = framesPerSecond
        let clock = view.frameClock ?? LoomFrameClock(view: view)
        guard !clock.manual else { return nil }
        view.frameClock = clock
        clock.useManualTime(period: 1 / Double(framesPerSecond))
        view.presentManualFrame(clock)
    }

    public func advance() {
        guard let view, let clock = view.frameClock else { return }
        view.flushManualFrame()
        frame += 1
        view.presentManualFrame(clock, at: 1 + time)
    }

    public func picture() -> CGImage? {
        guard let view else { return nil }
        view.flushManualFrame()
        view.rustPage?.prepareSnapshot()
        return view.renderer.picture()
    }
}

extension LoomPageLayers {
    /// The layers as the window shows them now, drawn with Core Animation's own renderer.
    func picture() -> CGImage? {
        guard #available(macOS 10.14, *), let device = LoomShaders.shared.device, let queue = LoomShaders.shared.queue else { return nil }
        LoomLayerTransaction.flush()
        var shown = root
        // A Rust page's planes are siblings of the renderer's layer: take them together.
        if let up = root.superlayer, let view = up.delegate as? LoomView, let planes = view.rustPage?.snapshotPlanes,
           [view.renderer.root, planes.lower, planes.main, planes.upper].contains(where: { $0 === root }) { shown = up }
        let width = Int((shown.bounds.width * scale).rounded()), height = Int((shown.bounds.height * scale).rounded())
        guard width > 0, height > 0, let copy = LoomLayerCopy(shown, presentation: true),
              let (_, target) = LoomShaders.shared.makeStillTarget(width: width, height: height),
              let clear = queue.makeCommandBuffer() else { return nil }
        let color = LoomCaptureClear(theme.color(nil, default: "background").converted(to: LoomRasterSpace.sRGB, intent: .defaultIntent, options: nil)?.components)
        let pass = MTLRenderPassDescriptor(clearing: target, to: MTLClearColorMake(color.red, color.green, color.blue, color.alpha))
        guard let encoder = clear.makeRenderCommandEncoder(descriptor: pass) else { return nil }
        encoder.endEncoding()
        clear.commit()
        let renderer = CARenderer(mtlTexture: target, options: [kCARendererColorSpace: LoomRasterSpace.sRGB, kCARendererMetalCommandQueue: queue])
        LoomLayerTransaction.begin(animated: false)
        let made = copy.make()
        made.isGeometryFlipped = false
        renderer.submitCapture(LoomElementCapture.canvas(made, layout: LoomCaptureCanvas(width: width, height: height, scale: scale)), flushAfterDetach: true)
        return LoomShaders.readBack(target)
    }
}

extension LoomView {
    @MainActor func flushManualFrame() {
        updateNow()
        LoomLayerTransaction.flush()
    }

    @MainActor func presentManualFrame(_ clock: LoomFrameClock, at timestamp: TimeInterval? = nil) {
        LoomLayerTransaction.begin(animated: false)
        if let timestamp {
            layer?.holdAnimations(at: timestamp)
            clock.advanceManual(to: timestamp)
        } else {
            layer?.holdAnimations(at: clock.frameTarget)
        }
        LoomLayerTransaction.commit()
        flushManualFrame()
    }
}
#endif

#if (DEBUG || LOOM_BENCH) && os(macOS)
import AppKit
import CLoomBridge
import LoomCore

public enum LoomHeadless {
    private static let settings = { () -> (enabled: Bool, rate: Int, canvas: LoomPictureCanvas) in
        var target = LoomPictureTarget()
        target.action = LOOM_TARGET_HEADLESS
        let canvas = loom_picture_layer_open(.init(), 1, false, &target, nil)
        return (target.accepted, Int(target.rate), canvas)
    }()
    public static let enabled = settings.enabled
    public static let scale: CGFloat = settings.canvas.scale
    public static let frame = CGRect(x: 0, y: 0, width: settings.canvas.frame.width, height: settings.canvas.frame.height)
    private static let device = MTLCreateSystemDefaultDevice()
    private static let queue = device?.makeCommandQueue()

    public static func start() {
        guard enabled else { return }
        LoomFrameClock.assumeVisible = true
        LoomFrameClock.benchRate = settings.rate
    }

    public static func image(of window: NSWindow) -> CGImage? {
        guard let root = window.contentView?.layer else { return nil }
        window.displayIfNeeded()
        display(root)
        LoomLayerTransaction.flush()
        guard let content = window.contentView else { return nil }
        let bounds = CGRect(origin: .zero, size: content.bounds.size)
        var target = LoomPictureTarget()
        target.action = LOOM_TARGET_WINDOW
        target.picture.width = root.bounds.width
        target.picture.height = root.bounds.height
        target.contentHeight = bounds.height
        let canvas = loom_picture_layer_open(.init(x: 0, y: 0, width: window.frame.width, height: window.frame.height), scale, false, &target, nil)
        guard let layers = layers(root, canvas) else { return nil }
        let frame = CGRect(x: 0, y: 0, width: canvas.frame.width, height: canvas.frame.height)
        return LoomRaster.image(in: frame, scale: scale, flipped: false, space: LoomRasterSpace.sRGB) { context in
            context.setFillColor(window.backgroundColor.cgColor)
            context.fill(frame)
            context.translateBy(x: 0, y: bounds.height)
            context.scaleBy(x: 1, y: -1)
            context.draw(layers, in: bounds)
        }
    }

    private static func display(_ layer: CALayer) {
        layer.displayIfNeeded()
        layer.sublayers?.forEach(display)
    }

    private static func layers(_ root: CALayer, _ side: LoomPictureCanvas) -> CGImage? {
        guard #available(macOS 10.14, *) else { return nil }
        guard side.width > 0, side.height > 0, let device, let queue, let copy = LoomLayerCopy(root, presentation: true)?.make() else { return nil }
        guard let texture = LoomElementCapture.clearedTexture(width: side.width, height: side.height, mipmapped: false, device: device, queue: queue) else { return nil }
        LoomLayerTransaction.begin(animated: false)
        copy.anchorPoint = .zero
        copy.position = .zero
        copy.transform = CATransform3DMakeScale(scale, scale, 1)
        let canvas = LoomActionlessCALayer()
        canvas.bounds = CGRect(x: 0, y: 0, width: side.width, height: side.height)
        canvas.anchorPoint = .zero
        canvas.addSublayer(copy)
        let renderer = CARenderer(mtlTexture: texture, options: [kCARendererColorSpace: LoomRasterSpace.sRGB, kCARendererMetalCommandQueue: queue])
        renderer.submitCapture(canvas, flushAfterDetach: false)
        let stagingDescriptor = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: side.width, height: side.height, mipmapped: false)
        stagingDescriptor.usage = .shaderRead
        stagingDescriptor.storageMode = .managed
        let rowBytes = LoomBitmap.rowBytes(side.width)
        guard let staging = device.makeTexture(descriptor: stagingDescriptor),
              let drained = queue.makeCommandBuffer(),
              let blit = drained.makeBlitCommandEncoder() else { return nil }
        blit.copy(from: texture, sourceSlice: 0, sourceLevel: 0, sourceOrigin: MTLOrigin(x: 0, y: 0, z: 0),
                  sourceSize: MTLSize(width: side.width, height: side.height, depth: 1),
                  to: staging, destinationSlice: 0, destinationLevel: 0, destinationOrigin: MTLOrigin(x: 0, y: 0, z: 0))
        blit.synchronize(resource: staging)
        blit.endEncoding()
        drained.commit()
        drained.waitUntilCompleted()
        guard drained.status == .completed else { return nil }
        var pixels = [UInt8](repeating: 0, count: rowBytes * side.height)
        staging.getBytes(&pixels, bytesPerRow: rowBytes, from: MTLRegionMake2D(0, 0, side.width, side.height), mipmapLevel: 0)
        guard let provider = CGDataProvider(data: Data(pixels) as CFData) else { return nil }
        return CGImage(width: side.width, height: side.height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: rowBytes,
                       space: LoomRasterSpace.sRGB, bitmapInfo: CGBitmapInfo(rawValue: LoomBitmap.bgra),
                       provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
    }
}
#endif

import Foundation
import LoomApp; import LoomCore
import LoomGeometry
#if LOOM_PORTABLE

public struct LoomInkScene {
    public let document: Document
    public let root: Element
    public let frame: CGRect
    public let theme: LoomTheme
    public let labels: [String: LoomCoreTextBackend.Label]
    package let session: LoomRustSession?
}

public protocol LoomInkBackend: LoomPictureBackend {
    func image(of scene: LoomInkScene, width: Int, height: Int, space: LoomColorSpace?, over previous: LoomPixelImage?) -> LoomPixelImage?
}

extension LoomPictureDrawing.Page {
    private var inkBackend: LoomInkBackend? { LoomPictureBackends.current as? LoomInkBackend }

    package var scene: LoomInkScene {
        LoomInkScene(document: document, root: root, frame: CGRect(origin: .zero, size: size), theme: measurer.theme, labels: labels, session: session)
    }

    public func attachmentImage() -> LoomImage? { renderedImage(scale: 2).map { LoomImage($0, size: size) } }

    public func renderedImage(scale: CGFloat, colorSpace: LoomColorSpace? = nil, over previous: LoomPixelImage? = nil) -> LoomPixelImage? {
        guard let pixels = Self.renderPixels(in: CGRect(origin: .zero, size: size), scale: scale, over: previous) else { return nil }
        return inkBackend?.image(of: scene, width: pixels.width, height: pixels.height, space: colorSpace, over: previous)
    }

    public func renderedImage(pixelWidth: Int, pixelHeight: Int, space: LoomColorSpace, quality: LoomPictureDrawing.Quality = .automatic, isOpaque: Bool = false) -> LoomPixelImage? {
        guard size.width > 0, size.height > 0, pixelWidth > 0, pixelHeight > 0 else { return nil }
        return inkBackend?.image(of: scene, width: pixelWidth, height: pixelHeight, space: space, over: nil)
    }

    @discardableResult
    public func draw(in context: LoomDrawingContext, dirtyRect: CGRect, flipped: Bool = true) -> Bool {
        (context as? LoomBitmapContext)?.draw(self, dirtyRect: dirtyRect) == true
    }

    func picture(in visible: CGRect, scale: CGFloat) -> (image: LoomPixelImage, frame: CGRect)? {
        let whole = CGRect(origin: .zero, size: size), shared = whole.intersection(visible)
        guard scale > 0, !shared.isNull, !shared.isEmpty else { return nil }
        guard let backend = LoomPictureBackends.current as? LoomContextPictureBackend else { return renderedImage(scale: scale).map { ($0, whole) } }
        let left = (shared.minX * scale).rounded(.down), top = (shared.minY * scale).rounded(.down)
        let right = (shared.maxX * scale).rounded(.up), bottom = (shared.maxY * scale).rounded(.up)
        let region = CGRect(x: left / scale, y: top / scale, width: (right - left) / scale, height: (bottom - top) / scale)
        return backend.image(of: scene, region: region, scale: scale).map { ($0, region) }
    }
}
#endif

public extension LoomPictureDrawing {
    final class Page {
        let document: Document
        let session: LoomRustSession?
        let measurer = TextSystem(theme: .light)
        private var resources = 0
        public private(set) var size = CGSize.zero
        #if LOOM_PORTABLE
        private var fonts = Value.null
        private var labels: [String: LoomCoreTextBackend.Label] = [:]
        private var root = Element.hostedLeaf(kind: .spacer, style: Style(), font: FontSpec(), foreground: nil, size: .zero)
        private(set) var drawnFrame = CGRect.null
        #else
        var drawing: LoomPictureDrawing?
        #endif

        public init(document: Document, trust: LoomTrust = .app) {
            #if !LOOM_PORTABLE
            LoomAccessibilityDisplay.installMotionSource()
            #endif
            self.document = document
            session = LoomRustSession(document, trust, .standard, measurementEnvironment: DefaultEnvironment(), text: measurer, settings: LoomRustSession.initialSurface)
        }

        public func geometry(of id: String) -> LoomInkGeometry? {
            guard size != .zero, var answer = session?.handle?.observe([.string("frame"), .string(id), .string("corners")]),
                  let frame = answer.rect(), let a = answer.double(), let b = answer.double(), let c = answer.double(), let d = answer.double() else { return nil }
            return LoomInkGeometry(frame: frame, topLeading: a, topTrailing: b, bottomLeading: c, bottomTrailing: d)
        }

        public func prepare(state: [String: Value], size: CGSize, theme: LoomTheme, images: [String: LoomPixelImage] = [:], fonts: [String: LoomFont] = [:], labels: [String: LoomCoreTextBackend.Label] = [:]) {
            self.size = .zero
            var resolved = theme
            if !images.isEmpty {
                resolved.contextImages = images
                resolved.images = { images[$0] ?? theme.images?($0) }
            }
            if !fonts.isEmpty { resolved.nativeFonts.merge(fonts) { _, override in override } }
            let old = measurer.theme
            let refonts = !old.sameFonts(resolved)
            measurer.theme = resolved
            if refonts { measurer.reset() }
            #if LOOM_PORTABLE
            let native = false
            drawnFrame = .null
            self.labels = labels
            resources &+= 1
            let colors = resolved.colors.compactMapValues { LoomTheme.srgbComponents($0).map { Value.list($0.map { .double(min(1, max(0, $0))) }) } }
            guard session?.request([.string("theme"), .record(colors), .null]) != nil else { return }
            let fonts = LoomThemeFonts.table(resolved.fontSizes, own: resolved.nativeFonts.mapValues(FontSpec.init)) { source, size, weight in
                let family = source == .host ? .current : resolved.fontFamily ?? .system
                return family == .system ? nil : FontSpec(family.font(size, weight: weight))
            }
            if fonts != self.fonts {
                guard session?.request([.string("send"), .null, .list([.int(10), fonts]), .bool(false)]) != nil else { return }
                session?.stats.fontTables &+= 1
                self.fonts = fonts
            }
            #else
            let native = true
            drawing = nil
            if refonts || resolved.images != nil || old.images != nil || resolved.icons != nil || old.icons != nil || resolved.imageScale != old.imageScale { resources &+= 1 }
            #endif
            let writes: [Value] = state.compactMap { name, value in document.slot(named: name).map { .list([.int($0), value]) } }
            let surface: [Value] = [.double(size.width), .double(size.height), .int(0), .int(1), .double(measurer.scale), .int(resolved.isDark ? 1 : 0), .null, .int(resources)]
            guard var reply = session?.request([.string("placedTree"), .list(surface), .list(writes), .bool(native)]), let placed = reply.size() else { return }
            self.size = placed
            #if LOOM_PORTABLE
            guard let tag = reply.byte(), let bounds: CGRect = (tag == 0 ? .null : tag == 2 ? .infinite : reply.rect()), let tree = reply.readTree(document) else {
                self.size = .zero
                return
            }
            root = tree
            drawnFrame = bounds
            #else
            drawing = LoomPictureDrawing(page: self, steps: &reply, labels: labels)
            #endif
        }
        internal static func renderPixels(in bounds: CGRect, scale: CGFloat, over previous: LoomPixelImage?) -> (width: Int, height: Int)? {
            guard scale > 0, LoomRuntimeLimits.isSane(bounds),
                  let pixels = LoomRuntimeLimits.bitmap(width: bounds.width, height: bounds.height, scale: scale) else { return nil }
            if let previous, previous.width != pixels.width || previous.height != pixels.height { return nil }
            return pixels
        }
    }
}

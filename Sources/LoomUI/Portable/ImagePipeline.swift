import Foundation
import LoomApp; import LoomCore
import LoomGeometry

public final class LoomImagePipeline: LoomImageSource {
    public typealias Deliver = LoomNamedPictures.Deliver
    public typealias Loader = LoomNamedPictures.Loader
    public typealias BakingLoader = LoomNamedPictures.BakingLoader

    #if os(Android)
    private static let readyBytes = 16 << 20
    #else
    private static let readyBytes = 64 << 20
    #endif
    static let cache = LoomImageCache<LoomImageKey>(byteLimit: readyBytes, countLimit: 4096)
    private static let work: OperationQueue = {
        let q = OperationQueue()
        q.name = "loom.images"
        q.maxConcurrentOperationCount = 2
        q.qualityOfService = .userInitiated
        return q
    }()
    private static let deliveries = LoomImageDeliveries(limit: 12, commit: { LoomFrameCommit.deliver($0) })
    private static let actions = LoomImageDeliveries(limit: .max, commit: { LoomFrameCommit.deliver($0) })

    private let requests = LoomImageLoads(cache: LoomImagePipeline.cache,
                                          queue: LoomImagePipeline.work, deliveries: LoomImagePipeline.deliveries)

    private let inlineMediaFactory: LoomInlineMediaFactory?

    public convenience init() { self.init(inlineMedia: nil) }
    private init(inlineMedia: LoomInlineMediaFactory?) { inlineMediaFactory = inlineMedia }

    public static func provideNamedPictures() {
        LoomNamedPictures.provide { names, inlineMedia in
            let pictures = LoomImagePipeline(inlineMedia: inlineMedia)
            for name in names {
                switch name {
                case let .plain(prefix, loader): pictures.register(prefix, loader: loader)
                case let .baking(prefix, loader): pictures.register(prefix, baking: loader)
                }
            }
            return pictures
        }
    }

    public static func background(_ block: @escaping () -> Void) { work.addOperation(block) }
    public static func onMain(_ action: @escaping () -> Void) { actions.add(action) }

    public func register(_ prefix: String, loader: @escaping Loader) {
        requests.register(.init(prefix: prefix, start: { key, deliver in loader(key.name, key.size, key.scale, deliver) },
                                render: { image, key in LoomImageTransform.apply(image, size: key.size, scale: key.scale, options: key.options) }))
    }

    public func register(_ prefix: String, baking loader: @escaping BakingLoader) {
        requests.register(.init(prefix: prefix, start: { key, deliver in loader(key.name, key.size, key.scale, key.options, deliver) },
                                render: { image, _ in LoomImagePipeline.raster(image) ?? image }))
    }

    public func handles(_ name: String) -> Bool { requests.handles(name) }
    public func appliesTransforms(_ name: String) -> Bool { handles(name) }

    public func inlineMedia(_ id: String, size: CGSize, tint: LoomColor) -> LoomInlineMedia? { inlineMediaFactory?(id, size, tint) }

    public func imageSize(_ name: String, scale: CGFloat) -> CGSize? { nil }

    public func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
        loadImage(name, size: size, scale: scale, options: LoomImageOptions(), update: update)
    }

    public static var cachedBytes: Int { cache.bytes }

    public static func purge() {
        cache.removeAll()
    }

    public func loadImage(_ name: String, size: CGSize, scale: CGFloat, options: LoomImageOptions, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
        requests.load(LoomImageKey(name: name, size: size, scale: scale, options: options), update: update)
    }

    public func hasReadyImage(_ name: String, size: CGSize, scale: CGFloat, options: LoomImageOptions) -> Bool {
        requests.hasReadyImage(LoomImageKey(name: name, size: size, scale: scale, options: options))
    }
}

public final class ImageDataTransformation {
    public let data: ImageRenderData
    public let prepare: ((TransformImageArguments, ImageRenderData, @escaping () -> Void) -> Void)?
    public let execute: (TransformImageArguments, ImageRenderData) -> LoomPicture?

    public init(data: ImageRenderData = ImageRenderData(nil, nil, false), prepare: ((TransformImageArguments, ImageRenderData, @escaping () -> Void) -> Void)? = nil, execute: @escaping (TransformImageArguments, ImageRenderData) -> LoomPicture? = { _, _ in nil }) {
        self.data = data
        self.prepare = prepare
        self.execute = execute
    }
}

public struct TransformImageResult {
    public let image: LoomPixelImage?
    public let highQuality: Bool

    public init(_ image: LoomPixelImage?, _ highQuality: Bool) {
        self.image = image
        self.highQuality = highQuality
    }
}

public extension LoomImagePipeline {
    static var deliverOnMain: (@escaping () -> Void) -> Void = { DispatchQueue.main.async(execute: $0) }
    static var redrawScope: (() -> Void) -> Void = { $0() }
}

public extension ImageDataTransformation {
    func render(_ arguments: TransformImageArguments, completion: @escaping (TransformImageResult?) -> Void) -> LoomImageRequest {
        let lock = NSLock()
        var cancelled = false
        let draw = {
            LoomImagePipeline.background {
                guard lock.withLock({ !cancelled }) else { return }
                var result: TransformImageResult?
                LoomImagePipeline.redrawScope {
                    guard let picture = self.execute(arguments, self.data) else { return }
                    guard lock.withLock({ !cancelled }) else { return }
                    result = TransformImageResult(picture.displayImage(content: true), picture.isHighQuality)
                }
                completion(result)
            }
        }
        if let prepare { prepare(arguments, data, draw) } else { draw() }
        return LoomImageRequest {
            lock.withLock { cancelled = true }
        }
    }
}

import CLoomBridge
import Foundation
import LoomCore

final class LoomWeakMemo<Object: AnyObject>: @unchecked Sendable {
    private let lock = NSLock()
    private weak var object: Object?

    func value(_ make: () -> Object?) -> Object? {
        lock.lock()
        defer { lock.unlock() }
        if let object { return object }
        let made = make()
        object = made
        return made
    }

    var isHeld: Bool {
        lock.lock()
        defer { lock.unlock() }
        return object != nil
    }
}

protocol LoomIconPixels: AnyObject {
    var pixelsWide: Int { get }
    var pixelsHigh: Int { get }
}

final class LoomIconImageModel<Mask: LoomIconPixels, Raster: AnyObject>: @unchecked Sendable {
    struct Source {
        let vector: LoomVector
        let scaling: LoomVectorTable.Scaling
        let raster: Raster
    }

    enum Picture {
        case mask(Mask)
        case colored
    }

    private let lock = NSRecursiveLock()
    private(set) var source: Source?
    private var rastered: UInt8 = 0
    private var masks: [Mask] = []

    func start(_ source: Source) { self.source = source }

    func exclusively<Result>(_ body: () -> Result) -> Result {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }

    var scales: [Int] {
        exclusively {
            var icon = LoomIconRequest()
            icon.action = LoomIconPrepare
            icon.prepared = rastered
            _ = loom_picture_layer_open(.init(), 1, false, nil, &icon)
            return icon.first == 0 ? [] : Array(icon.first...icon.last)
        }
    }

    func prepare(scale: Int, draw: (Source) -> Picture?) {
        exclusively {
            var icon = LoomIconRequest()
            icon.action = LoomIconPrepare
            icon.scale = Double(scale)
            icon.prepared = rastered
            _ = loom_picture_layer_open(.init(), 1, false, nil, &icon)
            guard icon.valid, let source, let picture = draw(source) else { return }
            if case let .mask(mask) = picture { masks.append(mask) }
            rastered |= icon.prepared
        }
    }

    func mask(width: Int, height: Int) -> Mask? {
        exclusively {
            guard let first = masks.first else { return nil }
            var icon = LoomIconRequest()
            icon.action = LoomIconMask
            icon.pixels = (width, height)
            icon.masks.0 = (first.pixelsWide, first.pixelsHigh)
            if masks.count > 1 { icon.masks.1 = (masks[1].pixelsWide, masks[1].pixelsHigh) }
            _ = loom_picture_layer_open(.init(), 1, false, nil, &icon)
            return icon.selected < 0 ? nil : masks[icon.selected]
        }
    }
}

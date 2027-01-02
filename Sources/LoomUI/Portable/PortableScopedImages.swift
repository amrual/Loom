#if LOOM_PORTABLE
import Foundation
import LoomApp; import LoomCore

public typealias LoomSampleBuffer = AnyObject

final class LoomPurgeableImages {
    let isPurged = true

    init?(copying images: [(LoomPixelImage, Data, UInt8)]) { return nil }

    static func canStore(_ image: LoomPixelImage) -> Bool { false }
    static func pixelData(_ image: LoomPixelImage) -> Data? { nil }
    func makeImage(slice: Int = 0) -> LoomPixelImage? { nil }
    func simulatePurge() {}
}

extension LoomScopedImageCache {
    private struct Anchored {
        weak var host: LoomHost?
        let scope: LoomImageDisplayScope
    }

    private static let anchorLock = NSLock()
    private static var anchored: [ObjectIdentifier: Anchored] = [:]

    func ownerCount(_ slot: Int) -> Int {
        isKnownUniquelyReferenced(&pictures[slot]!.image) ? 1 : .max
    }

    static func displayScope(for host: LoomHost) -> LoomImageDisplayScope? {
        reapDisplayScopes()
        anchorLock.lock()
        defer { anchorLock.unlock() }
        if let known = anchored[ObjectIdentifier(host)] { return known.scope }
        let scope = makeScope()
        anchored[ObjectIdentifier(host)] = Anchored(host: host, scope: scope)
        return scope
    }

    static func reapDisplayScopes() {
        anchorLock.lock()
        let lost = anchored.filter { $0.value.host == nil }
        for key in lost.keys { anchored[key] = nil }
        anchorLock.unlock()
        withExtendedLifetime(lost) {}
    }
}
#endif

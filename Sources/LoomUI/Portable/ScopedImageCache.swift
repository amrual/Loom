import CLoomBridge
import Foundation
import LoomApp; import LoomCore

public final class LoomImageDisplayScope {
    public let id: Int

    fileprivate init(id: Int) {
        self.id = id
    }

    deinit {
        LoomScopedImageCache.scopeClosed(id)
    }
}

public final class LoomScopedImageCache {
    struct Picture {
        var image: LoomPixelImage?
        let sample: LoomSampleBuffer?
        var store: LoomPurgeableImages?
        var slice = 0
    }

    private struct Candidate {
        let slot: Int
        let image: LoomPixelImage
        let generation: UInt64
        let used: TimeInterval
    }

    private struct Prepared {
        let slot: Int
        let generation: UInt64
        let used: TimeInterval
        let store: LoomPurgeableImages?
        let slice: Int
    }

    private final class WeakCache {
        weak var value: LoomScopedImageCache?
        init(_ value: LoomScopedImageCache) {
            self.value = value
        }
    }

    static let volatileMinimumCost = 8 * 1024
    public static func wallClock() -> TimeInterval { Date().timeIntervalSinceReferenceDate }

    private let clock: () -> TimeInterval

    private let lock = NSLock()
    private var storage: LoomImageStorage
    private var totals = LoomImageChange()
    private var removed = [0]
    var pictures: [Picture?] = []
    private var sweepTimer: DispatchSourceTimer?
    private var sweepScheduledAt: TimeInterval?
    private let sweepQueue = DispatchQueue(label: "loom.scopedImageCache.sweep", qos: .utility)

    public init(countLimit: Int, byteLimit: Int, volatileByteLimit: Int? = nil, idleTimeout: TimeInterval, closedScopeGrace: TimeInterval, volatileAfter: TimeInterval = .infinity, sweepInterval: TimeInterval = 60, clock: @escaping () -> TimeInterval = LoomScopedImageCache.wallClock) {
        let policy = LoomImageStoragePolicy(countLimit: countLimit, byteLimit: byteLimit, volatileByteLimit: volatileByteLimit ?? 0, idleTimeout: idleTimeout, closedScopeGrace: closedScopeGrace, volatileAfter: volatileAfter, sweepInterval: sweepInterval)
        storage = LoomImageStorage(index: 0, policy: policy, automatic: volatileByteLimit == nil)
        self.clock = clock
        LoomScopedImageCache.register(self)
    }

    deinit {
        sweepTimer?.cancel()
        if storage.index != 0 { _ = loom_bridge_free(storage.index) }
    }

    public func setImage(_ image: LoomPixelImage, sampleBuffer: LoomSampleBuffer?, forKey key: Int) {
        lock.lock()
        let released = write(Picture(image: image, sample: sampleBuffer), key: key)
        lock.unlock()
        withExtendedLifetime(released) {}
    }

    public func image(forKey key: Int) -> (LoomPixelImage, LoomSampleBuffer?)? {
        lock.lock()
        let slot = loom_image_due(storage.index, key, true, clock())
        guard slot != 0, let picture = pictures[slot - 1] else {
            lock.unlock()
            return nil
        }
        if let image = picture.image {
            lock.unlock()
            return (image, picture.sample)
        }
        let image = picture.store?.makeImage(slice: picture.slice)
        let released = write(image.map { Picture(image: $0, sample: picture.sample) }, key: key, restoring: image != nil)
        lock.unlock()
        withExtendedLifetime((picture, released)) {}
        return image.map { ($0, picture.sample) }
    }

    public func removeImage(forKey key: Int) {
        lock.lock()
        let released = write(nil, key: key)
        lock.unlock()
        withExtendedLifetime(released) {}
    }

    private func write(_ value: Picture?, key: Int, restoring: Bool = false) -> [Picture] {
        let wall = Self.wallClock()
        let resident = value?.image.map {
            LoomImageResident(image: Int(bitPattern: ObjectIdentifier($0)), cost: $0.bytesPerRow * $0.height, sample: value?.sample != nil)
        } ?? LoomImageResident()
        totals = loom_image_keeps_timer(&storage, key, resident, restoring, value == nil ? 0 : clock(), wall, sweepScheduledAt ?? .infinity, &removed, removed.count)
        let released = collectRemoved()
        if pictures.count < totals.capacity {
            pictures.append(nil)
            removed.append(0)
        }
        if totals.slot != 0 { pictures[totals.slot - 1] = value }
        if totals.count == 0 {
            stopSweepTimer()
        } else if value != nil, totals.delay.isFinite, !totals.keepTimer {
            armSweepTimer(delay: totals.delay, targetWall: wall + totals.delay)
        }
        return released
    }

    private func collectRemoved() -> [Picture] {
        var released: [Picture] = []
        for slot in removed.prefix(totals.removed) {
            if let picture = pictures[slot] { released.append(picture) }
            pictures[slot] = nil
        }
        return released
    }

    public func removeAll() {
        lock.lock()
        let old = storage.index, released = pictures
        storage.index = 0
        pictures = []
        removed = [0]
        totals = LoomImageChange()
        stopSweepTimer()
        lock.unlock()
        if old != 0 { _ = loom_bridge_free(old) }
        withExtendedLifetime(released) {}
    }

    var count: Int {
        lock.lock()
        defer { lock.unlock() }
        return totals.count
    }

    var cost: Int {
        lock.lock()
        defer { lock.unlock() }
        return totals.resident + totals.parked
    }

    var residentCost: Int {
        lock.lock()
        defer { lock.unlock() }
        return totals.resident
    }

    var volatileCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return totals.parkedCount
    }

    var volatileRegionCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return Set(pictures.compactMap { $0?.store.map(ObjectIdentifier.init) }).count
    }

    func isVolatile(forKey key: Int) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        let slot = loom_image_due(storage.index, key, false, 0)
        return slot != 0 && pictures[slot - 1]?.store != nil
    }

    func simulatePurge(forKey key: Int) {
        lock.lock()
        let slot = loom_image_due(storage.index, key, false, 0)
        let store = slot == 0 ? nil : pictures[slot - 1]?.store
        lock.unlock()
        store?.simulatePurge()
    }

    @discardableResult
    public func removeUnused() -> Int { sweep(pressure: true) }

    func sweep() {
        Self.reapDisplayScopes()
        _ = sweep(pressure: false)
    }

    private func observations() -> [LoomImageProbe] {
        var probes = [LoomImageProbe](repeating: LoomImageProbe(), count: pictures.count)
        for slot in pictures.indices where pictures[slot] != nil {
            probes[slot].owners = ownerCount(slot)
            probes[slot].storable = storage.policy.volatileAfter.isFinite && pictures[slot]?.image.map(LoomPurgeableImages.canStore) == true
            probes[slot].purged = pictures[slot]?.store?.isPurged == true
        }
        return probes
    }

    private func sweep(pressure: Bool) -> Int {
        var released: [Picture] = []
        var candidates: [Candidate] = []
        let now = clock()
        lock.lock()
        let cache = storage.index
        if !pressure, let scheduled = sweepScheduledAt, scheduled <= Self.wallClock() {
            sweepScheduledAt = nil
        }
        var probes = observations()
        totals = loom_image_expired(storage.index, now, pressure, false, &probes, probes.count)
        let bytes = totals.freed
        for (slot, probe) in probes.enumerated() {
            if probe.release, let picture = pictures[slot] {
                released.append(picture)
                pictures[slot] = nil
            } else if probe.park, let image = pictures[slot]?.image {
                candidates.append(Candidate(slot: slot, image: image, generation: probe.generation, used: probe.used))
            }
        }
        if candidates.isEmpty { rescheduleSweepTimer() }
        lock.unlock()
        released.removeAll()
        if !candidates.isEmpty { makeVolatile(&candidates, cache: cache) }
        return bytes
    }

    private func makeVolatile(_ candidates: inout [Candidate], cache: UInt64) {
        var prepared: [Prepared] = []
        var small: [(candidate: Candidate, data: Data)] = []
        func record(_ candidate: Candidate, store: LoomPurgeableImages?, slice: Int = 0) {
            prepared.append(Prepared(slot: candidate.slot, generation: candidate.generation, used: candidate.used, store: store, slice: slice))
        }
        for candidate in candidates {
            guard let data = LoomPurgeableImages.pixelData(candidate.image) else {
                record(candidate, store: nil)
                continue
            }
            if candidate.image.bytesPerRow * candidate.image.height < Self.volatileMinimumCost {
                small.append((candidate, data))
            } else {
                record(candidate, store: LoomPurgeableImages(copying: [(candidate.image, data)]))
            }
        }
        candidates.removeAll()
        var start = 0
        while start < small.count {
            var end = start + 1, bytes = small[start].candidate.image.bytesPerRow * small[start].candidate.image.height
            while end < small.count {
                let (next, overflow) = bytes.addingReportingOverflow(small[end].candidate.image.bytesPerRow * small[end].candidate.image.height)
                if overflow || next > LoomPurgeableImages.sharedRegionLimit { break }
                (bytes, end) = (next, end + 1)
            }
            let batch = small[start..<end]
            let store = LoomPurgeableImages(copying: batch.map { ($0.candidate.image, $0.data) })
            for (slice, item) in batch.enumerated() { record(item.candidate, store: store, slice: slice) }
            start = end
        }
        small.removeAll()

        var released: [Picture] = []
        lock.lock()
        guard cache == storage.index else { return lock.unlock() }
        var probes = observations()
        for item in prepared {
            probes[item.slot].generation = item.generation
            probes[item.slot].used = item.used
            probes[item.slot].prepared = item.store != nil
            probes[item.slot].rejected = item.store == nil
        }
        totals = loom_image_expired(storage.index, clock(), false, true, &probes, probes.count)
        for item in prepared where probes[item.slot].park && !probes[item.slot].release {
            if let picture = pictures[item.slot] { released.append(picture) }
            pictures[item.slot] = Picture(image: nil, sample: nil, store: item.store, slice: item.slice)
        }
        for slot in probes.indices where probes[slot].release {
            if let picture = pictures[slot] { released.append(picture) }
            pictures[slot] = nil
        }
        rescheduleSweepTimer()
        lock.unlock()
        withExtendedLifetime((released, prepared)) {}
    }

    private func contains(_ image: LoomPixelImage) -> Bool {
        lock.lock()
        defer { lock.unlock() }
        return loom_image_scope_exit(storage.index, 0, Int(bitPattern: ObjectIdentifier(image)), 0, nil, 0).found
    }

    private func attach(_ image: LoomPixelImage, to scope: Int) {
        lock.lock()
        _ = loom_image_scope_exit(storage.index, scope, Int(bitPattern: ObjectIdentifier(image)), clock(), nil, 0)
        lock.unlock()
    }

    private func closeScope(_ scope: Int) {
        lock.lock()
        totals = loom_image_scope_exit(storage.index, scope, 0, clock(), &removed, removed.count)
        let released = collectRemoved(), orphaned = totals.orphaned
        let grace = storage.policy.closedScopeGrace
        if totals.count == 0 { stopSweepTimer() }
        lock.unlock()
        if orphaned {
            sweepQueue.asyncAfter(deadline: .now() + grace) { [weak self] in
                self?.sweep()
            }
        }
        withExtendedLifetime(released) {}
    }

    private func rescheduleSweepTimer() {
        guard totals.count > 0, totals.delay.isFinite else { return stopSweepTimer() }
        armSweepTimer(delay: totals.delay, targetWall: Self.wallClock() + totals.delay)
    }

    private func armSweepTimer(delay: TimeInterval, targetWall: TimeInterval) {
        let timer: DispatchSourceTimer
        if let existing = sweepTimer {
            timer = existing
        } else {
            let created = DispatchSource.makeTimerSource(queue: sweepQueue)
            created.setEventHandler { [weak self] in
                self?.sweep()
            }
            created.resume()
            sweepTimer = created
            timer = created
        }
        timer.schedule(deadline: .now() + delay, leeway: .milliseconds(Int(min(delay, 60) * 100)))
        sweepScheduledAt = targetWall
    }

    private func stopSweepTimer() {
        sweepTimer?.cancel()
        sweepTimer = nil
        sweepScheduledAt = nil
    }
}

extension LoomScopedImageCache {
    private static let registryLock = NSLock()
    private static var registry: [WeakCache] = []
    private static var nextScopeId: Int = 0

    private static func register(_ cache: LoomScopedImageCache) {
        registryLock.lock()
        registry.removeAll(where: { $0.value == nil })
        registry.append(WeakCache(cache))
        registryLock.unlock()
    }

    private static var liveCaches: [LoomScopedImageCache] {
        registryLock.lock()
        defer { registryLock.unlock() }
        return registry.compactMap { $0.value }
    }

    @discardableResult
    public static func removeUnusedFromAll() -> Int {
        return liveCaches.reduce(0) { $0 + $1.removeUnused() }
    }

    public static func noteDisplayed(_ image: LoomPixelImage, in host: LoomHost) {
        let holders = liveCaches.filter { $0.contains(image) }
        guard !holders.isEmpty, let scope = displayScope(for: host) else {
            return
        }
        for cache in holders {
            cache.attach(image, to: scope.id)
        }
    }

    static func makeScope() -> LoomImageDisplayScope {
        registryLock.lock()
        defer { registryLock.unlock() }
        nextScopeId += 1
        return LoomImageDisplayScope(id: nextScopeId)
    }

    fileprivate static func scopeClosed(_ scope: Int) {
        for cache in liveCaches {
            cache.closeScope(scope)
        }
    }
}

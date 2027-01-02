import LoomApp; import LoomCore

public final class LoomImageCache<Key: Hashable> {
    private struct Entry {
        let image: LoomPixelImage?
        let bytes: Int
        let owned: Bool
        weak var owner: AnyObject?
        var preview: Int?
    }

    private struct Order {
        var keys: [Key] = []
        var head = 0
        var removed = 0
        var bytes = 0
        var count: Int { keys.count - head }

        mutating func trim(_ entries: inout [Key: Entry], bytes limit: Int, count capacity: Int, previews: Bool) {
            while count > 0 && (bytes > limit || count > capacity) {
                let key = keys[head]
                head += 1
                removed &+= 1
                if previews, entries[key]?.preview != removed { continue }
                if let old = entries.removeValue(forKey: key) { bytes -= old.bytes }
            }
            if head > 256 && head > count {
                keys.removeFirst(head)
                head = 0
            }
        }
    }

    private var entries: [Key: Entry] = [:]
    private var ready = Order()
    private var previews = Order()
    private var ownedSets = 0
    var bytes: Int { ready.bytes + previews.bytes }
    var previewBytes: Int { previews.bytes }
    var previewCount: Int { entries.count - ready.count }
    let byteLimit: Int
    let countLimit: Int

    public init(byteLimit: Int, countLimit: Int) {
        self.byteLimit = byteLimit
        self.countLimit = countLimit
    }

    var count: Int { entries.count }
    var keys: [Key] { Array(entries.keys) }

    public func get(_ key: Key, owner: AnyObject? = nil) -> LoomPixelImage?? {
        guard let entry = entries[key] else { return nil }
        if entry.owned {
            guard let current = entry.owner else { return nil }
            if let owner = owner, current !== owner { return nil }
        } else if owner != nil {
            return nil
        }
        return .some(entry.image)
    }

    func delivery(_ key: Key) -> (image: LoomPixelImage, final: Bool)? {
        guard let entry = entries[key], let image = entry.image else { return nil }
        return (image, entry.preview == nil)
    }

    func stage(_ key: Key, _ image: LoomPixelImage?) {
        let old = entries[key]
        if let old {
            guard old.preview != nil else { return }
            previews.bytes -= old.bytes
        }
        guard let image else { entries[key] = nil; return }
        if old == nil { previews.keys.append(key) }
        let ticket = old?.preview ?? (previews.removed &+ previews.count)
        let size = image.rasterByteCount
        entries[key] = Entry(image: image, bytes: size, owned: false, preview: ticket)
        previews.bytes += size
        previews.trim(&entries, bytes: byteLimit / 4, count: countLimit / 4, previews: true)
    }

    public func set(_ key: Key, _ image: LoomPixelImage?, owner: AnyObject? = nil) {
        set(key, image, bytes: image?.rasterByteCount ?? 0, owner: owner)
    }

    func reserve(_ key: Key, bytes: Int, owner: AnyObject?) {
        set(key, nil, bytes: bytes, owner: owner)
    }

    private func set(_ key: Key, _ image: LoomPixelImage?, bytes size: Int, owner: AnyObject?) {
        let old = entries.updateValue(Entry(image: image, bytes: size, owned: owner != nil, owner: owner), forKey: key)
        if let old, old.preview == nil {
            ready.bytes -= old.bytes
        } else {
            if let old { previews.bytes -= old.bytes }
            ready.keys.append(key)
        }
        ready.bytes += size
        if owner != nil {
            ownedSets += 1
            if ownedSets >= 256 {
                ownedSets = 0
                removeOrphans()
            }
        }
        ready.trim(&entries, bytes: byteLimit, count: countLimit, previews: false)
    }

    func removeOrphans() {
        remove { key in entries[key].map { $0.owned && $0.owner == nil } == true }
    }

    func remove(where match: (Key) -> Bool) {
        var removed = 0
        ready.keys.removeFirst(ready.head)
        ready.head = 0
        ready.keys.removeAll { key in
            guard match(key) else { return false }
            if let entry = entries.removeValue(forKey: key) { removed += entry.bytes }
            return true
        }
        ready.bytes -= removed
        for key in previews.keys[previews.head...] where match(key) { stage(key, nil) }
    }

    public func removeAll() {
        entries.removeAll()
        ready = Order()
        previews = Order()
    }
}

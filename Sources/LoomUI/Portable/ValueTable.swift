import Foundation

final class LoomValueTable<Key: Hashable, Value> {
    private let limit: Int
    private let lock = NSLock()
    private var known: [Key: Value] = [:]

    init(limit: Int) { self.limit = limit }

    func value(_ key: Key, make: () -> Value?) -> Value? {
        if let found = lock.withLock({ known[key] }) { return found }
        guard let made = make() else { return nil }
        lock.withLock {
            if known.count >= limit { known.removeAll(keepingCapacity: true) }
            known[key] = made
        }
        return made
    }
}

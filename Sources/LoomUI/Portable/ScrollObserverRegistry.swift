import LoomCore

struct LoomScrollObserverRegistry {
    private(set) var nextId = 0
    private(set) var entries: [(id: Int, strips: Bool, observer: (Element) -> Void)] = []

    mutating func add(strips: Bool = false, _ observer: @escaping (Element) -> Void) -> Int {
        nextId += 1
        entries.append((nextId, strips, observer))
        return nextId
    }

    mutating func remove(_ id: Int) { entries.removeAll { $0.id == id } }
}

#if LOOM_PORTABLE
extension LoomView {
    @discardableResult
    public func addScrollObserver(strips: Bool = false, _ observer: @escaping (Element) -> Void) -> Int {
        if scrollObservers.entries.isEmpty { prepareScrollObservation() }
        return scrollObservers.add(strips: strips, observer)
    }

    public func removeScrollObserver(_ id: Int) { scrollObservers.remove(id) }

    func notifyScrollObservers(_ element: Element, runtime: LoomRustSession? = nil) {
        guard element.kind == .scroll || element.kind == .hscroll && !element.style.pager else { return }
        for (_, strips, observer) in scrollObservers.entries {
            if let runtime, self.runtime !== runtime { break }
            if element.kind == .scroll || strips { observer(element) }
        }
    }
}
#endif

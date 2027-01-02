import LoomCore

struct LoomPendingChildren<Control: AnyObject> {
    private struct Item {
        weak var element: Element?
        let control: Control
    }

    var measured: [UInt64: (image: String, control: Control)] = [:]
    mutating func bind(_ slots: LoomPageSlots) {
        for (id, child) in measured {
            if let target = slots.mounts[id]?.element, target.style.image == child.image { hold(child.control, for: target) }
        }
        measured.removeAll(keepingCapacity: true)
    }
    private var items: [ObjectIdentifier: Item] = [:]

    var count: Int { items.count + measured.count }
    var isEmpty: Bool { items.isEmpty && measured.isEmpty }

    func control(for element: Element) -> Control? {
        let item = items[ObjectIdentifier(element)]
        return item?.element === element ? item?.control : nil
    }

    mutating func hold(_ control: Control, for element: Element) {
        items = items.filter { $0.value.element != nil }
        items[ObjectIdentifier(element)] = Item(element: element, control: control)
    }

    mutating func take(for element: Element) -> Control? {
        let item = items.removeValue(forKey: ObjectIdentifier(element))
        return item?.element === element ? item?.control : nil
    }
}

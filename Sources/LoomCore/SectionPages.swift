import CLoomBridge
import Foundation
import LoomGeometry

public struct LoomSectionPages: Equatable, Sendable {
    public enum Placement: UInt8, Sendable { case detached, parked, page }

    public let count: Int
    public private(set) var selected: Int
    public private(set) var order: [Int] = []
    public private(set) var offset: CGFloat = 0
    public private(set) var generation = 0
    private var parked: Int?
    private var stamps: [Int: UInt64] = [:]

    public init(count: Int, selected: Int) {
        self.count = max(1, count)
        self.selected = max(0, min(selected, self.count - 1))
    }

    public var others: [Int] { order.filter { $0 != selected } }
    public var distant: [Int] { order.filter { $0 != selected && min($0, selected) + 1 < max($0, selected) } }
    public func contains(_ index: Int) -> Bool { (0..<count).contains(index) }
    public func isAttached(_ index: Int) -> Bool { order.contains(index) }

    public func placement(of index: Int) -> Placement {
        isAttached(index) ? (parked == index ? .parked : .page) : .detached
    }

    public func frame(of index: Int, size: CGSize, rightToLeft: Bool) -> CGRect {
        let x = (index == selected ? 0 : index < selected ? -size.width : size.width) + offset
        return CGRect(origin: CGPoint(x: rightToLeft ? -x : x, y: 0), size: size)
    }

    public func position(width: CGFloat) -> CGFloat { width > 0 ? CGFloat(selected) - offset / width : CGFloat(selected) }

    public func target(width: CGFloat, velocity: CGFloat) -> Int {
        let frame = LoomPagingFrame(selected: Int64(selected), count: Int64(count), offset: offset, width: width,
                                    disabled: false, rtl: false, sections: true, hasVelocity: true, velocity: velocity)
        return Int(loom_paging_handle(0, false, 0, 0, 0, 0, 0, false, 0, frame).target)
    }

    public func slot(_ index: Int) -> String { "page:\(index):\(stamps[index, default: 0])" }
    public func index(ofSlot name: String) -> Int? { order.first { slot($0) == name } }

    public mutating func replaceContent(at index: Int) {
        if contains(index) { stamps[index, default: 0] &+= 1 }
    }

    public mutating func attach(_ index: Int, parked: Bool) {
        if parked { self.parked = index }
        let at = index == selected ? order.endIndex : order.firstIndex(of: selected) ?? order.endIndex
        order.insert(index, at: at)
    }

    public mutating func detach(_ index: Int) {
        order.removeAll { $0 == index }
        if parked == index { parked = nil }
    }

    public mutating func interrupt() { generation &+= 1 }
    public mutating func beginSettle() -> Int {
        interrupt()
        parked = nil
        return generation
    }

    public mutating func catchSettle(at shown: CGFloat?, rightToLeft: Bool) {
        _ = beginSettle()
        if let shown { offset = rightToLeft ? -shown : shown }
    }

    public mutating func select(_ index: Int) -> Bool {
        defer { selected = index }
        return selected != index
    }

    public mutating func center() { offset = 0 }
    public mutating func restart(count: Int, selected: Int) {
        let current = generation
        self = Self(count: count, selected: selected)
        generation = current
    }

    public mutating func track(_ delta: CGFloat, width: CGFloat) -> Int? {
        let travel = LoomPagingState.travel(offset, adding: delta, selected: selected, count: count, width: width)
        offset = travel.offset
        if travel.neighbor >= 0, !isAttached(travel.neighbor) { return travel.neighbor }
        parked = nil
        return nil
    }

    public static func mounts(_ mounted: [Bool]) -> [(page: Int, above: Int)] {
        var above = mounted.startIndex
        return mounted.indices.compactMap { page in
            guard !mounted[page] else { return nil }
            if above <= page { above = mounted[page...].firstIndex(of: true) ?? mounted.endIndex }
            return above < mounted.endIndex ? (page, above) : nil
        }
    }
}

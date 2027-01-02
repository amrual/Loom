import Foundation

enum LoomOverMediaOrder {
    static let enabled = ProcessInfo.processInfo.environment["TG_LOOM_SCROLL_MEDIA_ORDER"] != "0"
}

enum HostedPaintOrder {
    static func restacked<View: AnyObject>(_ current: [View], hosted: [(rank: Int, view: View)]) -> [View]? {
        guard hosted.count > 1 else { return nil }
        let wanted = hosted.sorted { $0.rank < $1.rank }
        let members = Set(wanted.map { ObjectIdentifier($0.view) })
        let slots = current.indices.filter { members.contains(ObjectIdentifier(current[$0])) }
        guard zip(slots, wanted).contains(where: { current[$0.0] !== $0.1.view }) else { return nil }
        var ordered = current
        for (slot, item) in zip(slots, wanted) { ordered[slot] = item.view }
        return ordered
    }
}

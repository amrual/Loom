import Foundation
import LoomGeometry
import LoomCore

final class LoomTooltips {
    private static let delay = 0.15
    private weak var view: LoomPlatformView?
    private let refresh: () -> Void
    private(set) var rects: [CGRect] = [], tags: [Int] = [], owners: [Int: NSMutableString] = [:]
    private(set) var isWaiting = false
    private var due = 0.0

    init(_ view: LoomPlatformView, refresh: @escaping () -> Void) { (self.view, self.refresh) = (view, refresh) }

    var regions: [LoomTooltipRegion] { zip(rects, tags).map { LoomTooltipRegion(rect: $0, text: owners[$1]?.description ?? "") } }

    func wait() {
        due = ProcessInfo.processInfo.systemUptime + Self.delay
        guard !isWaiting else { return }
        isWaiting = true
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.delay) { [weak self] in self?.fire() }
    }

    private func fire() {
        let rest = due - ProcessInfo.processInfo.systemUptime
        if rest > 0.005 {
            DispatchQueue.main.asyncAfter(deadline: .now() + rest) { [weak self] in self?.fire() }
            return
        }
        isWaiting = false
        refresh()
    }

    func show(_ found: [LoomTooltipRegion]) {
        guard let view else { return }
        let prefix = LoomTooltipRegion.unchanged(found, since: rects)
        for i in 0..<prefix {
            if let owner = owners[tags[i]], !owner.isEqual(to: found[i].text) { owner.setString(found[i].text) }
        }
        guard prefix != found.count || prefix != rects.count else { return }
        for tag in tags[prefix...] {
            view.removeToolTip(tag)
            owners.removeValue(forKey: tag)
        }
        tags.removeSubrange(prefix...)
        rects.removeSubrange(prefix...)
        for region in found[prefix...] {
            rects.append(region.rect)
            let owner = NSMutableString(string: region.text)
            let tag = view.addToolTip(region.rect, owner: owner, userData: nil)
            tags.append(tag)
            owners[tag] = owner
        }
    }
}

extension LoomView {
    public var tooltipRegions: [(rect: CGRect, text: String)] { tooltips.regions.map { ($0.rect, $0.text) } }

    func syncTooltips(includingProjection: Bool = false) {
        guard includingProjection || renderLayerHost == nil && !tooltips.isWaiting else { return }
        let clip = projectedRect(fromView: bounds)
        var found = rustPage?.tooltipRegions(in: clip)
            ?? (hasTooltips ? runtime.request(LoomTooltipRegion.question(clip) + [.null, .double(0)], observing: true).flatMap(LoomTooltipRegion.read) : nil)
            ?? []
        if renderLayerHost != nil {
            for i in found.indices { found[i].rect = viewRect(fromProjection: found[i].rect) }
        }
        tooltips.show(found)
    }
}

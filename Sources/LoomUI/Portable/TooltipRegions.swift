import Foundation
import LoomCore
import LoomGeometry

struct LoomTooltipRegion: Equatable {
    var rect: CGRect
    var text: String

    static func unchanged(_ found: [LoomTooltipRegion], since registered: [CGRect]) -> Int {
        var count = 0
        while count < found.count, count < registered.count, found[count].rect == registered[count] { count += 1 }
        return count
    }

    static func question(_ clip: CGRect) -> [Value] {
        [.string("tooltips"), .double(clip.minX), .double(clip.minY), .double(clip.width), .double(clip.height)]
    }

    static func read(_ answer: LoomRustReader) -> [LoomTooltipRegion]? {
        var reader = answer
        guard let count = reader.count() else { return nil }
        var regions: [LoomTooltipRegion] = []
        for _ in 0..<count {
            guard let rect = reader.rect(), let text = reader.text() else { return nil }
            regions.append(LoomTooltipRegion(rect: rect, text: text))
        }
        return regions
    }
}

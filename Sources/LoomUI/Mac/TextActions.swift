import Foundation
import LoomCore

extension TextBox {
    var spokenLinks: Value { .list(links.map { .list([.int($0.range.location), .int($0.range.length), .string($0.target)]) }) }

    func actionRects(_ index: Int) -> [CGRect] {
        actions.indices.contains(index) ? actions[index].frames { rects(for: [$0]) } : []
    }

    func actionHit(at point: CGPoint) -> (index: Int, rect: CGRect)? {
        LoomTextActionRules.firstHit(in: actions, isArea: { $0.range == nil }) { index, _ in
            actionRects(index).first { $0.contains(point) }
        }.map { ($0.index, $0.frame) }
    }
}

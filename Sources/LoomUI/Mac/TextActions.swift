import Foundation
import LoomCore

extension TextBox {
    var spokenLinks: Value { .list(links.map { .list([.int($0.range.location), .int($0.range.length), .string($0.target)]) }) }

    func actionRects(_ index: Int) -> [CGRect] {
        actions.indices.contains(index) ? actions[index].frames { rects(for: [$0]) } : []
    }
}

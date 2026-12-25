package struct NodeTraits: OptionSet {
    package let rawValue: UInt8
    package init(rawValue: UInt8) { self.rawValue = rawValue }

    package static let transition = NodeTraits(rawValue: 1)
    package static let matchedGeometry = NodeTraits(rawValue: 2)
    package static let pointer = NodeTraits(rawValue: 4)
    package static let tooltip = NodeTraits(rawValue: 8)
    package static let conditional = NodeTraits(rawValue: 16)
    package static let ownLocals = NodeTraits(rawValue: 32)
    package static let containerTransitionInDocument = NodeTraits(rawValue: 64)
    package static let selector = NodeTraits(rawValue: 128)
    package static let all = NodeTraits(rawValue: .max)

    init(of node: Node, _ exprs: [Expr]) {
        self = []
        switch node.kind {
        case .stepSlider: insert(.pointer)
        case .conditional: insert(.conditional)
        case .bind, .forEach: insert(.ownLocals)
        default: break
        }
        for prop in node.props {
            switch prop.key {
            case .transition: insert(.transition)
            case .matchedGeometry: insert(.matchedGeometry)
            case .hoverColor, .cursor, .onTextAction, .markdown, .spans, .selectable: insert(.pointer)
            case .tooltip: insert(.tooltip)
            default: break
            }
            if case let .expr(index) = prop.value, exprs.indices.contains(Int(index)), exprs[Int(index)].selector != nil { insert(.selector) }
        }
    }

    static func table(_ nodes: [Node], _ exprs: [Expr]) -> [NodeTraits] {
        var table = nodes.map { NodeTraits(of: $0, exprs) }
        let swaps = nodes.contains { node in node.kind != .text && node.props.contains { $0.key == .contentTransition } }
        var entered = [Bool](repeating: false, count: nodes.count)
        var left = entered
        var path: [(node: Int, next: Int)] = []
        for start in nodes.indices where !entered[start] {
            entered[start] = true
            path.append((start, 0))
            while let (node, next) = path.last {
                if next < nodes[node].children.count {
                    path[path.count - 1].next += 1
                    let child = Int(nodes[node].children[next])
                    guard nodes.indices.contains(child) else { continue }
                    if left[child] {
                        table[node].formUnion(table[child])
                    } else if entered[child] {
                        table[node] = .all
                    } else {
                        entered[child] = true
                        path.append((child, 0))
                    }
                } else {
                    left[node] = true
                    path.removeLast()
                    if let parent = path.last { table[parent.node].formUnion(table[node]) }
                }
            }
        }
        return swaps ? table.map { $0.union(.containerTransitionInDocument) } : table
    }
}

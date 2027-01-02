import LoomGeometry

public struct LoomElementReach {
    public enum Obstacle: Equatable {
        case hidden(around: String?)
        case empty
        case outside
        case clipped(by: String)
        case covered
    }

    public struct Advice {
        public let outside: String
        public let clipped: String

        public init(outside: String, clipped: String) {
            self.outside = outside
            self.clipped = clipped
        }
    }

    public let element: Element
    public let bounds: CGRect
    public let frame: (Element) -> CGRect

    public init(_ element: Element, in bounds: CGRect, frame: @escaping (Element) -> CGRect) {
        self.element = element
        self.bounds = bounds
        self.frame = frame
    }

    private func ask(advice: Advice? = nil, responds: Bool = true) -> (visible: CGRect, obstacle: Obstacle?, hiddenReason: String?, tapProblem: String?) {
        let whole = frame(element)
        var ancestors: [Value] = []
        var parent = element.parent
        while let current = parent {
            let r = frame(current)
            ancestors.append(.list([
                .string(current.style.id), .bool(Self.isHidden(current)), .bool(Self.clips(current)), .bool(current.kind.isScroll),
                .double(Double(r.minX)), .double(Double(r.minY)), .double(Double(r.width)), .double(Double(r.height))
            ]))
            parent = current.parent
        }
        guard var reader = loomPageAsk([
            .string("elementReach"),
            .double(Double(bounds.minX)), .double(Double(bounds.minY)), .double(Double(bounds.width)), .double(Double(bounds.height)),
            .double(Double(whole.minX)), .double(Double(whole.minY)), .double(Double(whole.width)), .double(Double(whole.height)),
            .bool(Self.isHidden(element)), .bool(element.style.disabled), .bool(responds),
            .string(advice?.outside ?? ""), .string(advice?.clipped ?? ""), .list(ancestors)
        ]), let hasVisible = reader.byte() else { return (.null, nil, nil, nil) }
        let visible: CGRect
        if hasVisible == 1, let x = reader.double(), let y = reader.double(), let w = reader.double(), let h = reader.double() {
            visible = CGRect(x: x, y: y, width: w, height: h)
        } else {
            visible = .null
        }
        guard let code = reader.byte(), let detail = reader.text(), let hasHidden = reader.byte() else { return (visible, nil, nil, nil) }
        let obstacle: Obstacle?
        switch code {
        case 1: obstacle = .hidden(around: detail.isEmpty ? nil : detail)
        case 2: obstacle = .empty
        case 3: obstacle = .outside
        case 4: obstacle = .clipped(by: detail)
        case 5: obstacle = .covered
        default: obstacle = nil
        }
        let hiddenReason = hasHidden == 1 ? reader.text() : nil
        let tapProblem = reader.byte() == 1 ? reader.text() : nil
        return (visible, obstacle, hiddenReason, tapProblem)
    }

    public var visibleFrame: CGRect { ask().visible }
    public var isVisible: Bool { let shown = visibleFrame; return !shown.isNull && !shown.isEmpty }
    public var obstacle: Obstacle? { ask().obstacle }
    public func hiddenReason(_ advice: Advice) -> String? { ask(advice: advice).hiddenReason }
    public func tapProblem(_ advice: Advice, responds: (Element) -> Bool) -> String? { ask(advice: advice, responds: responds(element)).tapProblem }

    static func isHidden(_ e: Element) -> Bool { e.style.hidden || e.style.opacity <= 0 }
    static func clips(_ e: Element) -> Bool { e.kind.isScroll || e.style.clip }
}

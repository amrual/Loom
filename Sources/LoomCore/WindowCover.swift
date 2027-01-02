import LoomGeometry

public enum LoomWindowCover {
    private static func styleArgs(_ s: ElementStyle, alpha: (ColorRef) -> CGFloat) -> [Value] {
        let material: String
        if case let .record(look) = s.backdrop { material = look["material"]?.text ?? "" } else { material = "" }
        return [
            .bool(s.hidden), .double(Double(s.opacity)), .double(Double(s.cornerRadius)),
            .bool(s.corners != .null), .bool(s.mask != .null), .double(Double(s.rotation)), .double(Double(s.scale)),
            .double(s.background.map { Double(alpha($0)) } ?? 0), .string(material)
        ]
    }

    private static func node(_ e: Element, frame: (Element) -> CGRect, alpha: (ColorRef) -> CGFloat) -> Value {
        let r = frame(e)
        return .list(styleArgs(e.style, alpha: alpha) + [
            .double(Double(r.minX)), .double(Double(r.minY)), .double(Double(r.width)), .double(Double(r.height)),
            .list(e.layoutChildren.map { node($0, frame: frame, alpha: alpha) })
        ])
    }

    public static func hides(_ area: CGRect, by e: Element, frame: (Element) -> CGRect, alpha: (ColorRef) -> CGFloat) -> Bool {
        var reader = loomPageAsk([
            .string("windowCover"), .double(Double(area.minX)), .double(Double(area.minY)), .double(Double(area.width)), .double(Double(area.height)),
            node(e, frame: frame, alpha: alpha)
        ])
        return reader?.byte() == 1
    }

    public static func covers(_ s: ElementStyle, alpha: (ColorRef) -> CGFloat) -> Bool? {
        guard var reader = loomPageAsk([.string("windowCoverNode")] + styleArgs(s, alpha: alpha)),
              let code = reader.byte(), code > 0 else { return nil }
        return code == 2
    }
}

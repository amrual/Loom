import LoomGeometry

public enum LoomWindowCover {
    public static func hides(_ area: CGRect, by e: Element, frame: (Element) -> CGRect, alpha: (ColorRef) -> CGFloat) -> Bool {
        guard !area.isEmpty, let covers = covers(e.style, alpha: alpha), frame(e).insetBy(dx: -0.5, dy: -0.5).contains(area) else { return false }
        return covers || e.layoutChildren.contains { hides(area, by: $0, frame: frame, alpha: alpha) }
    }

    public static func covers(_ s: ElementStyle, alpha: (ColorRef) -> CGFloat) -> Bool? {
        guard !s.hidden, s.opacity >= 1, s.cornerRadius <= 0, s.corners == .null, s.mask == .null, s.rotation == 0, s.scale == 1 else { return nil }
        if let color = s.background, alpha(color) >= 1 { return true }
        if case let .record(look) = s.backdrop, look["material"]?.text == LoomMaterialKind.ultraDark.rawValue { return true }
        return false
    }
}

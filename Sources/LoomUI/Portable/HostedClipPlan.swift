import LoomCore

enum HostedClipPlan {
    enum Clip {
        case bounds
        case viewport
    }

    static func clip(of e: Element, viewports: Bool) -> Clip? {
        if viewports, e.kind == .hscroll, !e.style.pager { return .viewport }
        return e.style.clip ? .bounds : nil
    }
}

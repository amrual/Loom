public enum LoomLazyAnchor {
    public static func isAttached(_ element: Element, in runtime: LoomRustSession) -> Bool {
        var current = element
        while let parent = current.parent { current = parent }
        return current === runtime.root
    }
}

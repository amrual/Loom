import LoomCore

extension LoomPageView {
    public var loomThemeKey: Value { .int(theme.identity) }
    public func loomColorComponents(_ color: Value) -> Value {
        LoomThemeComponents.value(of: color) { ref in theme.colorOrNil(ref).flatMap { LoomTheme.srgbComponents($0) } }
    }
}

#if LOOM_PORTABLE
extension LoomView {
    public var loomBackingScale: Value { .double(Double(themeScale)) }
    public func loomObserveTheme(_ changed: @escaping () -> Void) -> () -> Void {
        willObserveTheme()
        return themeListeners.add(changed)
    }

    package func notifyThemeListeners() {
        themeListeners.notify()
    }
}
#endif

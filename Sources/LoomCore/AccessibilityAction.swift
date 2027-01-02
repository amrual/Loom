public extension Element {
    func accessibilityPressAction(trust: LoomTrust) -> Int32? { trust == .app ? style.onAccessibilityPress : nil }
}

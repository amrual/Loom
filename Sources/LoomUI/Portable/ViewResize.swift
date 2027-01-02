struct LoomSizeChange {
    let forcesUpdate: Bool
    private let passes: Int

    init(keepsLayout: Bool, committed: Bool, passes: Int) {
        forcesUpdate = !keepsLayout || !committed
        self.passes = passes
    }

    func needsUpdate(hasHost: Bool, passes: Int) -> Bool {
        !hasHost || passes == self.passes
    }
}

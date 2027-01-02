import LoomCore

protocol LoomPausableLayer: LoomAnimatedLayer {
    var holdsAnimations: Bool { get }
    var animationNames: [String] { get }
    func repeatsForever(_ name: String) -> Bool
    func forEachPausableChild(_ body: (LoomPausableLayer) -> Void)
}

protocol LoomPausedLayerStore: AnyObject {
    func holdsPaused(_ layer: LoomPausableLayer) -> Bool
    func notePaused(_ layer: LoomPausableLayer)
}

enum LoomInactivePauseTree {
    static func pauseRepeating(in layer: LoomPausableLayer, store: LoomPausedLayerStore) {
        let names = layer.animationNames
        if !names.isEmpty {
            if layer.holdsAnimations {
                if store.holdsPaused(layer) { return }
            } else if names.contains(where: layer.repeatsForever) {
                layer.pauseAnimations()
                store.notePaused(layer)
                return
            }
        }
        layer.forEachPausableChild { pauseRepeating(in: $0, store: store) }
    }
}

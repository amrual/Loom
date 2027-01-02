#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomGeometry
import LoomNavigation

final class LoomScrollPaths: LoomViewPlugin {
    private static let key = "loom.scrollPath."

    private struct Installed {
        weak var layer: LoomPlatformLayer?
        let change: LoomScrollPath.Change, transform: LoomTransform3D, corner: CGPoint
    }

    private weak var view: LoomView?
    private var contents: [LoomScrollPathContent] = []
    private var installed: [ObjectIdentifier: Installed] = [:]

    init(view: LoomView) { self.view = view }

    var blocksScrollFastPath: Bool { false }

    func detach(_ view: LoomView) { stopAll() }

    func didRender(_ view: LoomView) {
        contents = view.mountedLayers.compactMap { $0.isCurrent ? $0.hosted as? LoomScrollPathContent : nil }
        for content in contents { content.onScrollPathsChange = { [weak self] in self?.follow() } }
        contents.forEach { $0.pageDidRender() }
        follow()
    }

    func didScroll(_ view: LoomView, _ scroll: Element) { follow() }

    func follow() {
        guard let view, !contents.isEmpty, let scroll = view.scrollIndex.first(in: view.runtime) else { return stopAll() }
        let offset = scroll.scrollOffset.y
        LoomLayerTransaction.still {
            var live: Set<ObjectIdentifier> = []
            for content in contents {
                for (host, path) in content.scrollPaths {
                    guard let layer = host as? LoomPlatformLayer, let change = path.change(at: offset) else { continue }
                    install(change, on: layer, around: path.corner(of: layer.bounds.size))
                    live.insert(ObjectIdentifier(layer))
                }
            }
            for id in installed.keys where !live.contains(id) { stop(id) }
        }
    }

    private func install(_ change: LoomScrollPath.Change, on layer: LoomPlatformLayer, around held: CGPoint) {
        let id = ObjectIdentifier(layer), transform = LoomTransform3D(affine: layer.affineTransform)
        let corner = CGPoint(x: held.x - layer.bounds.width * layer.anchorPoint.x, y: held.y - layer.bounds.height * layer.anchorPoint.y)
        if let old = installed[id], old.layer === layer, old.change == change, old.corner == corner,
           old.transform == transform, layer.animationKeys()?.contains(Self.key + "position") == true { return }
        installed[id] = Installed(layer: layer, change: change, transform: transform, corner: corner)
        func apply(_ path: String, _ value: LoomAnimatedValue?) {
            let key = Self.key + path
            guard let value else { layer.removeAnimation(forKey: key); return }
            layer.animationPlayer.add(path, [value, value], begin: LoomHostMotion.now() - 1, duration: 0,
                                      [.stays, .fillsAfter, path == "position" ? .additive : []], forKey: key)
        }
        apply("position", .point(change.move))
        apply("transform", change.scale == 1 ? nil : .transform(.scale(change.scale, about: corner).concatenating(transform)))
        apply("opacity", change.opacity.map(LoomAnimatedValue.number))
    }

    private func stop(_ id: ObjectIdentifier) {
        guard let layer = installed.removeValue(forKey: id)?.layer else { return }
        for path in ["position", "transform", "opacity"] { layer.removeAnimation(forKey: Self.key + path) }
    }

    private func stopAll() { for id in Array(installed.keys) { stop(id) } }
}
#endif

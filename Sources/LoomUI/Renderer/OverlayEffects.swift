import Foundation
import LoomCore
import LoomUI

final class OverlayEffects {
    static func uses(_ document: Document) -> Bool {
        document.functions.contains("effects.play") || document.functions.contains("effects.fly")
    }

    private weak var screen: Screen?
    private var refreshQueued = false
    var host: ((_ name: String, _ arguments: [Value], _ call: LoomCall) -> Bool)?

    init(screen: Screen) {
        self.screen = screen
    }

    func refreshFactory() {
        guard let screen, let view = screen.hostingView, let surface = screen.hostedPage?.surface,
              (surface.flags & 4194304 != 0) != (view.overlayEffects == nil), !refreshQueued else { return }
        if screen.drawing || view.isUpdating {
            refreshQueued = true
            DispatchQueue.main.async { [weak self] in
                self?.refreshQueued = false
                self?.refreshFactory()
            }
            return
        }
        _ = screen.updateHostedPage(surface.size, scale: surface.scale, time: screen.clock.now)
    }

    var count: Int {
        guard var reply = screen?.hostedPage?.observe([.string("effectCount")]) else { return 0 }
        return reply.count() ?? 0
    }

    func install(in libraries: LoomLibraries, for document: Document) -> LoomLibraries {
        let names = ["effects.play", "effects.fly"].filter(document.functions.contains)
        guard !names.isEmpty else { return libraries }
        let result = LoomLibraries().merged(with: libraries)
        for name in names {
            result.implementAction(name) { [weak self] args, call in
                _ = self?.host?(name, args, call)
            }
        }
        return result
    }
}

extension Screen: LoomEffectSurface {
    package func refreshEffectFactory() {
        if OverlayEffects.uses(document) { overlayEffects.refreshFactory() }
    }
}

import Foundation
import LoomCore
import LoomCoreAnimation

public final class LoomKeyframePlayer {
    public typealias Target = LoomKeyframePlaybackTarget<any LoomKeyframeTarget>

    private let view: LoomChromePage?

    public init(document: Document?) {
#if LOOM_PORTABLE
        view = document.map { LoomView(document: $0, frame: CGRect(x: 0, y: 0, width: 1, height: 1), trust: .app, startsSources: false, rendersInitially: false) }
#else
        view = document.map { LoomMacPageView.chrome($0, context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 1, height: 1)) }
#endif
    }

    public convenience init(bundled id: String, bundle: Bundle) {
        let data = bundle.url(forResource: id, withExtension: "loomb", subdirectory: "Loom").flatMap { try? Data(contentsOf: $0) }
        self.init(document: data.flatMap { try? Document(data: $0, limits: .bundled) })
    }

    @discardableResult
    public func play(_ event: String, _ arguments: [Value] = [], _ targets: [Target], completion: (() -> Void)? = nil) -> Bool {
        guard let view, view.handle(event, arguments) else { completion?(); return false }
        var played = false
        for target in targets {
            guard let layer = target.layer else { continue }
            if view.playKeyframes(of: target.carrier, onto: layer, flipped: target.flippedParent, holdsLastFrame: target.holdsLastFrame, completion: played ? nil : completion) {
                played = true
            }
        }
        if !played { completion?() }
        return played
    }
}

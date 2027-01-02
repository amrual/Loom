#if LOOM_PORTABLE
import LoomUI

public final class LoomScenePlugin: LoomViewPlugin {
    public struct Stats {
        public let metal = false
    }

    public let stats = Stats()

    private init() {}

    public func didRender(_: LoomView) {}
    public func detach(_: LoomView) {}

    @_spi(LoomTools) public func withSnapshot<T>(_ capture: () -> T) -> T? { capture() }
}
#endif

#if LOOM_PORTABLE
import Foundation
import LoomCore

extension LoomView {
    @_spi(LoomDesktop) public var scrollPathPage: LoomView? {
        sequence(first: self as LoomHostView, next: \.viewAround).lazy.compactMap { $0 as? LoomView }.first { $0.documentLayer == nil }
    }

    var pageOffset: CGFloat? {
        guard runtime.document.hasScrollPaths, let page = scrollPathPage else { return nil }
        page.surface.wakeForReading()
        return page.scrollIndex.first(in: page.runtime)?.scrollOffset.y
    }
}
#endif

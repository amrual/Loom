import Foundation
import LoomApp; import LoomBridge
import LoomCore

final class LoomRenderedTextState {
    private(set) var generation = UUID()
    #if LOOM_PORTABLE
    var scrolls: [LoomViewScrolling.Watched] = []
    func invalidate() { (generation, scrolls) = (UUID(), []) }
    #else
    func invalidate() { generation = UUID() }
    #endif
}

#if LOOM_PORTABLE
extension LoomView {
    public func renderedTextSnapshot(maximumGlyphs: Int = 262_144) -> LoomRenderedTextSnapshot {
        precondition(Thread.isMainThread)
        let state = renderedTextState ?? LoomRenderedTextState(); renderedTextState = state
        state.invalidate()
        func empty(_ omissions: Set<LoomRenderedTextSnapshot.Omission>) -> LoomRenderedTextSnapshot { .init(generation: state.generation, segments: [], omissions: omissions) }
        guard !hasPendingUpdate, let page = pageToFind() else { return empty([.pendingUpdate]) }
        guard !isHiddenOrHasHiddenAncestor else { return empty([]) }
        guard let glyphs = readShownTexts(state, page), var reply = page.observe([.string("findGlyphs"), .null, .int(max(0, maximumGlyphs)), .list(glyphs)]),
              let generation = reply.count(), let omitted = reply.byte(), let count = reply.count() else { return empty([.pendingUpdate]) }
        let segments = (0..<count).compactMap { index -> LoomRenderedTextSegment? in
            guard let start = reply.count(), let text = reply.text() else { return nil }
            return .init(id: LoomRenderedTextID(generation: state.generation, index: index), text: text, sourceRange: NSRange(location: start, length: text.utf16.count))
        }
        let kinds: [(UInt8, LoomRenderedTextSnapshot.Omission)] = [(1, .unrealizedContent), (2, .unsupportedContent), (4, .limitExceeded)]
        return LoomRenderedTextSnapshot(generation: state.generation, segments: segments, omissions: Set(kinds.filter { omitted & $0.0 != 0 }.map(\.1)), texts: (page, generation))
    }
    public func isCurrent(_ snapshot: LoomRenderedTextSnapshot) -> Bool {
        precondition(Thread.isMainThread)
        return !hasPendingUpdate && renderedTextState?.generation == snapshot.generation
    }
    public func renderedRowsDidChange() { invalidateRenderedText() }
    public func spoilersDidChange() { invalidateRenderedText() }
    func projectionTheme(images: ((String) -> LoomPixelImage?)?) -> LoomTheme {
        var projection = theme
        (projection.images, projection.prefetchImages, projection.wallpaperProvider, projection.hostTextContentFilter) = (images, nil, nil, nil); return projection
    }
    func dropRenderedText() { renderedTextState?.invalidate() }
}
#endif

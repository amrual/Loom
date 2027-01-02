import Foundation
import LoomApp
import LoomBridge
import LoomCore

public final class LoomPageFinder {
    public var onResult: (([String: Value]) -> Void)?
    private let projection: LoomTextFindProjection
    private weak var page: (any LoomPageView)?
    private var query = "", basis = Value.null, told: UInt8?, waits = false

    public init(projection: LoomTextFindProjection) { self.projection = projection }
    deinit { close() }

    public func find(_ query: String, in page: (any LoomPageView)?) {
        if self.page !== page { close() }
        (self.page, self.query) = (page, query)
        page?.rowSession?.onRendered = { [weak self] in self?.follow() }
        begin(keeps: false)
    }

    public func close() {
        _ = ask([.string("findText"), .null, .null, .bool(false)])
        page?.rowSession?.onRendered = nil
        redraw()
        (page, query, told) = (nil, "", nil)
    }

    public func select(_ index: Int) {
        guard told == 1, ask([.string("findSelect"), .int(index)]) != nil else { return }
        redraw()
        page?.updateNow()
    }

    private func ask(_ question: [Value]) -> LoomRustReader? { page?.rowSession?.handle?.observe(question) }

    private func redraw() {
        guard let session = page?.rowSession else { return }
        session.dirty = true
        session.delegate?.loomRuntimeNeedsFlush(session)
    }

    private var currentBasis: Value {
        guard let page, let environment = page.rowSession?.environment else { return .null }
        return .list([.int(page.theme.identity), .int(LoomTextMetrics.fontsRevision), page.loomBackingScale,
                      .string(environment.loomLocale.identifier), .string(environment.loomTimeZone.identifier)])
    }

    private func begin(keeps: Bool) {
        (basis, told) = (currentBasis, nil)
        _ = ask([.string("findText"), .string(query), basis, .bool(keeps)])
        redraw()
        follow()
    }

    private func follow() {
        guard !waits, !query.isEmpty else { return }
        waits = true
        DispatchQueue.main.async { [weak self] in
            self?.waits = false
            self?.advance()
        }
    }

    private func advance() {
        guard !query.isEmpty, let page, let session = page.rowSession else { return }
        if basis != currentBasis { return begin(keeps: true) }
        page.updateNow()
        let environment = LoomFindProjectionEnvironment(functions: session.document.functions, projection: projection, live: session.environment)
        #if LOOM_PORTABLE
        let text = (page as? LoomView)?.searchMeasurer(projection) ?? session.text
        #else
        let text = session.text
        #endif
        guard var reply = session.searchRows([.string("findNext"), .int(4)], environment: environment, text: text),
              let status = reply.byte(), let count = reply.count(), let kept = reply.count() else { return }
        if status == 0 { follow() }
        guard status != told else { return }
        if told == nil, status != 0 { onResult?(["status": "searching", "count": 0]) }
        told = status
        if status == 1 { redraw() }
        onResult?(["status": status == 0 ? "searching" : status == 1 ? "complete" : "incomplete", "count": .int(count), "kept": kept == UInt32.max ? .null : .int(kept)])
    }
}

#if LOOM_PORTABLE
extension LoomView {
    func searchMeasurer(_ projection: LoomTextFindProjection) -> TextMeasurer? { surface.textMeasurer(projectionTheme(images: projection.image)) }

    func projectionTheme(images: ((String) -> LoomPixelImage?)?) -> LoomTheme {
        var projection = theme
        (projection.images, projection.prefetchImages, projection.wallpaperProvider, projection.hostTextContentFilter) = (images, nil, nil, nil)
        return projection
    }
}
#endif

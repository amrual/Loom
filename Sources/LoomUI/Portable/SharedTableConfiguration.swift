import Foundation
import LoomCore

public extension LoomPageView {
    func configureTable(from document: Document, margin: CGFloat? = nil, keep: CGFloat? = nil) {
        guard case let .record(options)? = document.meta["table"] else { return }
        #if LOOM_PORTABLE
        (self as? LoomView)?.configureRows(from: document, options, margin: margin, keep: keep)
        #else
        if let value = options["aboveNatives"] { aboveNativesInScrolls = value.isTruthy }
        if let value = options["liftContent"] { liftsContentOverMedia = value.isTruthy }
        #endif
    }
}

#if LOOM_PORTABLE
private extension LoomView {
    func configureRows(from document: Document, _ options: LoomRecord, margin: CGFloat?, keep: CGFloat?) {
        if let duration = document.meta["structuralAnimation"]?.asFiniteDouble { structuralAnimation = duration }
        if let background = document.meta["background"]?.asString { backgroundToken = background }
        if let focus = document.meta["acceptsFocus"] { acceptsFocus = focus.isTruthy }
        if let value = options["suppressRowMotion"] { suppressesRowMotion = value.isTruthy }
        if let value = margin ?? (options["margin"]?.asFiniteDouble.map { CGFloat($0) }) { lazyMargin = value }
        if let pad = options["padViewport"] { lazyViewportPadding = pad.isTruthy ? lazyMargin : 0 }
        if let value = keep ?? (options["keep"]?.asFiniteDouble.map { CGFloat($0) }) { lazyKeep = value }
    }
}
#endif

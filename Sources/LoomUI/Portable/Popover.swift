import Foundation
import LoomBridge
import LoomCore

extension LoomPageView {
    public func pageRect(id: String, skipHidden: Bool = false, layoutOnly: Bool = false) -> CGRect? { pageRect(id, skipHidden: skipHidden, layoutOnly: layoutOnly) }
    internal func pageRect(_ id: String, skipHidden: Bool, layoutOnly: Bool) -> CGRect? {
        #if os(macOS) && !LOOM_PORTABLE
        if let direct = self as? LoomMacPageView { return direct.session.handle?.pageRect(id, skipHidden, layoutOnly) }
        guard let view = self as? LoomView, let page = view.rustPage, page.isLive else { return nil }
        return (layoutOnly ? page.frame(of: id) : page.rect(of: id, skipHidden: skipHidden)).map(view.viewRect(fromProjection:))
        #else
        return (self as? LoomView)?.presentedPage?.pageRect(id, skipHidden, layoutOnly)
        #endif
    }

    public func visiblePopoverAnchor(_ id: String) -> CGRect? { try? popoverTarget(id).rect }

    public var openingID: String? {
        guard rowSession?.isHandlingDirectInput == true else { return nil }
        #if os(macOS) && !LOOM_PORTABLE
        if let direct = self as? LoomMacPageView {
            guard var reader = direct.session.handle?.observe([.string("openingId")]), let id = reader.text(), !id.isEmpty else { return nil }
            return id
        }
        #endif
        return (self as? LoomView)?.activeElement.flatMap { $0.style.id.isEmpty ? nil : $0.style.id }
    }

    public func popoverLocation(_ id: String) -> (() -> CGRect?)? { try? requiredPopoverLocation(id) }

    public func requiredPopoverLocation(_ id: String) throws -> () -> CGRect? {
        guard window != nil else { throw LoomPageFailure.unavailable }
        let held = try popoverTarget(id).receipt
        return { [weak self, windowAttachment] in
            self?.windowAttachment == windowAttachment ? try? self?.popoverTarget(id, holding: held).rect : nil
        }
    }

    func popoverTarget(_ id: String, holding receipt: Value? = nil) throws -> (rect: CGRect, receipt: Value) {
        guard !isHiddenOrHasHiddenAncestor else { throw LoomPageFailure.absent }
        let view = self as? LoomView
        #if os(macOS) && !LOOM_PORTABLE
        let direct = (self as? LoomMacPageView)?.session
        guard let page = view?.presentedPage ?? direct?.handle else { throw LoomPageFailure.pending }
        var scope = receipt ?? ((view?.runtime ?? direct)?.isHandlingDirectInput == true ? .string("opening") : .null)
        if receipt == nil, let opening = view?.rustPage?.openingIdentity(id) { scope = handle(page.id, opening) }
        #else
        guard let page = view?.presentedPage else { throw LoomPageFailure.pending }
        let scope = receipt ?? (view?.runtime.isHandlingDirectInput == true ? .string("opening") : .null)
        #endif
        let slide = view?.pageSlide ?? (.null, 0)
        func handle(_ generation: UInt64, _ identity: UInt64) -> Value { .list([.int(Int(truncatingIfNeeded: generation)), .int(Int(truncatingIfNeeded: identity))]) }
        var reader = try LoomRustReader(page.observation([.string("popoverAnchor"), .string(id), slide.0, .double(slide.1), scope]))
        guard let generation = reader.integer(8), let identity = reader.integer(8), let frame = reader.rect(), reader.isAtEnd else { throw LoomBridgeError.failed }
        let rect = (view?.viewRect(fromProjection: frame) ?? frame).intersection(visibleRect)
        guard !rect.isEmpty else { throw LoomPageFailure.absent }
        return (rect, handle(generation, identity))
    }
}

public final class LoomPopoverRules {
    private let rules = LoomBridgeObject.open("popover")
    public init() {}
    public func tell(_ command: [Value]) -> [Double] {
        var numbers: [Double] = [], reply = rules?.tell(command)
        while let number = reply?.double() { numbers.append(number) }
        return numbers
    }
}

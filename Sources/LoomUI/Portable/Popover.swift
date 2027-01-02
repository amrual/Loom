import Foundation
import LoomBridge
import LoomCore

extension LoomPageView {
    public func pageRect(id: String, skipHidden: Bool = false, layoutOnly: Bool = false) -> CGRect? { pageRect(id, skipHidden: skipHidden, layoutOnly: layoutOnly) }
    internal func pageRect(_ id: String, skipHidden: Bool, layoutOnly: Bool) -> CGRect? {
        presentedPage?.pageRect(id, skipHidden, layoutOnly)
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
        #if LOOM_PORTABLE
        return (self as? LoomView)?.activeElement.flatMap { $0.style.id.isEmpty ? nil : $0.style.id }
        #else
        return nil
        #endif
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
        guard let page = presentedPage else { throw LoomPageFailure.pending }
        let scope = receipt ?? (isHandlingDirectInput ? .string("opening") : .null)
        func handle(_ generation: UInt64, _ identity: UInt64) -> Value { .list([.int(Int(truncatingIfNeeded: generation)), .int(Int(truncatingIfNeeded: identity))]) }
        var reader = try LoomRustReader(page.observation([.string("popoverAnchor"), .string(id), .null, .double(0), scope]))
        guard let generation = reader.integer(8), let identity = reader.integer(8), let frame = reader.rect(), reader.isAtEnd else { throw LoomBridgeError.failed }
        let rect = frame.intersection(visibleRect)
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

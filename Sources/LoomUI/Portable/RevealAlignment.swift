import Foundation
import LoomCore

public enum LoomRevealEdge: String, Equatable {
    case top
    case bottom
}

public enum LoomRevealMode: Equatable {
    case centered(flash: Bool)
    case minimal(edge: LoomRevealEdge, previous: String?)
}

public final class LoomPendingReveal {
    public let id: String
    public let mode: LoomRevealMode
    public var waitingForLazyRows = false
    private var placementCompletion: (() -> Void)?

    public init(id: String, mode: LoomRevealMode, placementCompletion: (() -> Void)? = nil) {
        (self.id, self.mode, self.placementCompletion) = (id, mode, placementCompletion)
    }

    public func takePlacementCompletion() -> (() -> Void)? {
        defer { placementCompletion = nil }
        return placementCompletion
    }

    func finishPlacement() {
        guard let placed = takePlacementCompletion() else { return }
        if Thread.isMainThread { placed() } else { DispatchQueue.main.async(execute: placed) }
    }

    func leave(for next: LoomPendingReveal?) { if next !== self { takePlacementCompletion()?() } }

    enum Step: Equatable {
        case reschedule
        case wait
        case center(flash: Bool)
        case place(edge: LoomRevealEdge, previous: String?)
    }

    var isMinimal: Bool { if case .minimal = mode { return true }; return false }

    func isDue(isPresent: @autoclosure () -> Bool) -> Bool {
        (isMinimal && !waitingForLazyRows) || isPresent()
    }

    func recheck(canPlace: @autoclosure () -> Bool) -> Bool {
        guard isMinimal else { return true }
        guard canPlace() else { return false }
        waitingForLazyRows = false
        return true
    }

    func step(replacedBy current: LoomPendingReveal?, isPresent: @autoclosure () -> Bool, realizes: @autoclosure () -> Bool) -> Step {
        guard current?.id == id && current?.mode == mode else { return .reschedule }
        if case let .centered(flash) = mode { return .center(flash: flash) }
        guard current === self, case let .minimal(edge, previous) = mode else { return .reschedule }
        guard isPresent() || (!waitingForLazyRows && realizes()) else { waitingForLazyRows = true; return .wait }
        return .place(edge: edge, previous: previous)
    }
}

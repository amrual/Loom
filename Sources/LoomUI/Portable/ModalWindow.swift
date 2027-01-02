import LoomCore

extension LoomHostWindow {
    var currentFocus: LoomFocusReturn { LoomFocusReturn(focusTarget, host: focusedHost) }
    public func focusRestorer() -> () -> Bool {
        let saved = currentFocus
        return { [weak self] in
            guard let self, let target = saved.target(in: self, allowing: { _ in true }) else { return false }
            return self.focus(target)
        }
    }
}

extension LoomPlatformWindow {
    var modals: ModalWindow {
        if let host = modalHost as? ModalWindow { return host }
        let host = ModalWindow(self)
        modalHost = host
        return host
    }
    @_spi(LoomDesktop) public var modalViews: [LoomPlatformView]? { modals.top(placed: true).map { [$0.frame.page, ModalSheet.held(in: $0.frame.page)].compactMap { $0 } } }
}

final class ModalWindow {
    private static let rules = LoomRules(document: LoomPlans.modal, trust: .app)
    private weak var window: LoomPlatformWindow?
    private(set) var answer = LoomRecord()
    var id: Value { .int(number(self)) }

    init(_ window: LoomPlatformWindow) { self.window = window }

    deinit {
        if answer["blockers"] != nil { ask("forget", [id]) }
    }

    func number(_ object: AnyObject?) -> Int {
        object.map { Int(bitPattern: ObjectIdentifier($0)) } ?? 0
    }

    @discardableResult
    func ask(_ name: String, _ arguments: [Value]) -> LoomRecord {
        guard var reader = Self.rules.pageSession?.handle?.tell([.string("modal"), .string(name)] + arguments),
              case let .record(reply) = reader.value() else { return LoomRecord() }
        if case let .record(next) = reply["window"] {
            let previous = answer
            answer = next
            if previous["blur"] != next["blur"] {
                if let old = sheet(previous["blur"]), !old.isClosing { old.frame.set("blurShown", .bool(false)) }
                sheet(next["blur"])?.frame.set("blurShown", .bool(true))
            }
            if (previous["covers"]?.asList ?? []) != next["covers"]?.asList, let parent = window?.contentView {
                #if LOOM_PORTABLE
                for view in LoomView.liveViews.live where view.isInside(parent) {
                    view.refreshInlinePlayback()
                }
                #else
                for view in LoomRustSession.owners.compactMap({ $0 as? LoomMacPageView }) where view.isInside(parent) { view.refreshInlinePlayback() }
                #endif
            }
        }
        return reply
    }

    func sheet(_ value: Value?) -> ModalSheet? {
        value?.asList?[1].asInt.flatMap { ModalSheet.sheets[$0]?() }
    }

    private var redirected: [ModalSheet] {
        ModalSheet.live.filter { [weak window] modal in
            guard let window, !modal.isClosing, modal.window !== window, let listener = modal.page?.events else { return false }
            return LoomDocumentModal.host.presents(listener, window)
        }
    }

    func top(placed: Bool) -> ModalSheet? {
        let redirects = redirected.map(\.identity)
        if redirects.isEmpty { return sheet(answer[placed ? "placedTop" : "top"]) }
        return sheet(ask("top", [id, .bool(placed), .list(redirects)])["top"])
    }

    func coversNavigation(inside own: LoomPlatformView?) -> Bool {
        if let own, let front = sheet(answer["navigationException"]), own.isInside(front.frame.page) { return false }
        return answer["covered"] == .bool(true) || redirected.contains { _ in true }
    }

    func covers(_ view: LoomPlatformView) -> Bool {
        answer["covers"]?.asList?.contains {
            guard let root = sheet($0)?.frame.page, let parent = root.superview else { return false }
            return parent.subviews.prefix { $0 !== root }.contains { view.isInside($0) }
        } == true
    }

    func accessible(in root: LoomPlatformView) -> [LoomPlatformView]? {
        guard window?.contentView === root else { return nil }
        let siblings = root.subviews
        for owner in answer["blockers"]?.asList ?? [] {
            guard let id = owner.asInt, let page = ModalSheet.sheets[id]?()?.frame.page,
                  !page.isHidden, let index = siblings.firstIndex(of: page) else { continue }
            return Array(siblings[index...])
        }
        return nil
    }
}

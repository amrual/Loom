import AppKit
import LoomGeometry
import LoomCore

extension Document {
    func inspect(_ details: Bool, _ ask: ([Value]) -> LoomRustReader?, keeping previous: (UInt64) -> Element? = { _ in nil }, _ visit: (UInt64, Element, Int, String) -> Bool) {
        var skip = 0
        while var r = ask([.string("inspect"), .int(skip), .int(128), .bool(details)]), let next = r.count() {
            while !r.isAtEnd {
                guard let length = r.count(), var record = r.slice(length), let depth = record.count(), let path = record.text(),
                      let identity = record.integer(8), let node = record.count(), let direction = record.byte(), let frame = record.rect() else { return }
                guard let element = record.target(self, node, previous(identity), true) else { return }
                element.adoptRustFrame(frame, direction: direction, rendered: true, measured: direction & 4 != 0)
                if !visit(identity, element, depth, path) { return }
            }
            guard next > skip else { return }
            skip = next
        }
    }
}

@_spi(LoomTools) extension LoomPageView {
    public func inspectionRows() -> [[String: Any]] { inspection(.everything) }

    public func agentTree(limit: Int, details: Bool = false, element: String? = nil, question: String? = nil, tokens: Int = 8000) -> [[String: Any]] {
        inspection(ElementInspectionQuery(limit: limit, details: details, element: element, question: question, tokens: tokens))
    }

    private func inspection(_ query: ElementInspectionQuery) -> [[String: Any]] {
        guard let session = rowSession else { return [] }
        if hasPendingUpdate { updateNow() }
        return LoomElementInspector(self, session).projectedTree(query) { details, visit in
            session.document.inspect(details, { session.handle?.observe($0) }) { visit($1, $2, $3) }
        }
    }

    public func automationTap(_ query: String) -> Bool {
        guard let root = automationElements else { return false }
        return withExtendedLifetime(root) { AutomationInspectionPolicy.findTappable(in: root, query: query, isInteractive: takesTap).map { automationTap($0) } == true }
    }

    public func automationType(_ text: String, into id: String) -> Bool {
        guard let root = automationElements else { return false }
        return withExtendedLifetime(root) { automationElement(id, in: root).map { automationType(text, into: $0) } == true }
    }

    package var automationElements: Element? { automationElements { _, _ in } }

    package func automationElements(_ visit: (UInt64, Element) -> Void) -> Element? {
        guard let session = rowSession else { return nil }
        if hasPendingUpdate { updateNow() }
        let page = session.handle
        var reply = page?.observe([.string("revision")])
        let revision = reply?.integer(8)
        var branch: [Element] = []
        session.document.inspect(true, { session.handle?.observe($0) }) { identity, element, depth, _ in
            readScroll(of: element, identity)
            if let page, let revision {
                element.renderObject = LoomRowReference([page.id, revision, identity].map { .int(Int(truncatingIfNeeded: $0)) })
            }
            visit(identity, element)
            branch.removeLast(max(0, branch.count - depth))
            element.adoptSlot(element.frame, under: branch.last)
            branch.last?.children.append(element)
            branch.append(element)
            return true
        }
        return branch.first
    }

    package func readScroll(of element: Element, _ identity: UInt64) {
        guard element.kind.isScroll, let scroll = LoomPageScroll(rowSession?.handle, named: element.style.id), scroll.identity == identity else { return }
        (element.scrollOffset, element.contentSize) = (scroll.scrollOffset, scroll.contentSize)
    }

    package func automationElement(_ id: String, in root: Element) -> Element? {
        let found = RenderedInspection.elements(in: root, limit: 64) { $0.style.id == id }
        return found.first { !$0.frame.isEmpty } ?? found.first
    }

    package func takesTap(_ element: Element) -> Bool { element.isInteractive(nativeKinds: []) }

    package func automationReach(_ element: Element) -> LoomElementReach { LoomElementReach(element, in: bounds, frame: \.frame) }

    public func automationTap(_ element: Element, at local: CGPoint? = nil) -> Bool {
        guard let session = rowSession else { return false }
        return session.withoutDirectInput {
            guard automationReach(element).isVisible else { return false }
            if element.style.disabled && element.kind == .button { return true }
            guard takesTap(element) else { return element.style.disabled }
            guard LoomPointerPress.canActivate(element, isBusy: session.hasBusy && element.isInBusySubtree) else { return false }
            guard session.writeToggle(element, to: element.style.value == 0), let action = element.style.onTap else { return true }
            let frame = element.frame, point = local ?? CGPoint(x: frame.width / 2, y: frame.height / 2)
            let place = [point.x, point.y, frame.minX + point.x, frame.minY + point.y].map { Value.double(Double($0)) }
            session.perform(action: action, on: element, arguments: element.style.tapPoint ? place + [LoomPlatformView.keyModifiers([])] : [])
            return true
        }
    }

    public func automationType(_ text: String, into element: Element) -> Bool {
        guard element.style.secretField.isEmpty,
              AutomationActionPolicy.canType(visible: automationReach(element).isVisible, disabled: element.style.disabled,
                                             isTextField: element.kind == .textField || element.kind == .searchField,
                                             hasBindingOrChange: element.style.binding != nil || element.style.onChange != nil) else { return false }
        guard let session = rowSession else { return false }
        return session.withoutDirectInput { session.write(.string(element.style.text + text), to: element) }
    }

    package func automationSelect(_ element: Element, index: Int) -> Bool {
        guard let session = rowSession, AutomationActionPolicy.canSelect(isSegments: element.kind == .segments, disabled: element.style.disabled,
                                                                        busy: session.hasBusy && element.isInBusySubtree) else { return false }
        let style = element.style
        if Double(index) != style.value { session.write(.int(index), to: element) }
        if let action = style.onTap { session.perform(action: action, on: element, arguments: [.int(index)]) }
        return true
    }

    package func automationMenu(_ element: Element, at local: CGPoint? = nil) -> Bool {
        guard automationReach(element).isVisible, element.menuOwner != nil, let page = self as? LoomMacPageView else { return false }
        let frame = element.frame, point = local ?? CGPoint(x: frame.width / 2, y: frame.height / 2)
        return NSEvent.mouseEvent(with: .rightMouseDown, location: convert(CGPoint(x: frame.minX + point.x, y: frame.minY + point.y), to: nil), modifierFlags: [], timestamp: 0,
                                  windowNumber: window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1).map(page.opensMenu) == true
    }

    package func automationKey(_ name: String) -> Bool {
        guard let chord = LoomKeyChord(name),
              let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: NSEvent.ModifierFlags(rawValue: chord.modifiers.rawValue), timestamp: 0,
                                           windowNumber: window?.windowNumber ?? 0, context: nil, characters: chord.characters,
                                           charactersIgnoringModifiers: chord.characters, isARepeat: false, keyCode: chord.keyCode) else { return false }
        keyDown(with: event)
        return true
    }
}

extension LoomElementInspector {
    init(_ view: any LoomPageView, _ runtime: LoomRustSession) {
        self.init(runtime: runtime, bounds: view.bounds, drawnFrameInRoot: \.frame, isInteractive: { $0.isInteractive(nativeKinds: []) },
                  inspectionColor: { view.theme.color($0, default: "text").converted(to: LoomRasterSpace.sRGB, intent: .defaultIntent, options: nil)?.components },
                  inspectionText: { style, width in
            let font = view.theme.font(style.font)
            func shape(_ width: CGFloat) -> LoomTextMeasure.Shaped? { LoomTextMeasure.shape(style.text, font: font, kern: style.kerning, maxWidth: width, lineLimit: nil) }
            guard let full = shape(1_000_000) else { return ("\(font.fontName) \(font.pointSize)", nil, 0) }
            return ("\(font.fontName) \(font.pointSize)", full.width, width.flatMap(shape)?.lines.count ?? 0)
        })
    }
}

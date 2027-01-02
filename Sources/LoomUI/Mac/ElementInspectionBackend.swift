import AppKit
import LoomGeometry
import LoomCore

extension Document {
    func inspect(_ details: Bool, _ ask: ([Value]) -> LoomRustReader?, keeping previous: (UInt64) -> Element? = { _ in nil }, _ visit: (UInt64, Element, Int, String) -> Bool) {
        var skip = 0, branch: [(element: Element, level: Int)] = []
        while var r = ask([.string("inspect"), .int(skip), .int(128), .bool(details)]), let next = r.count() {
            while !r.isAtEnd {
                guard let length = r.count(), var record = r.slice(length), let depth = record.count(), let path = record.text(),
                      let identity = record.integer(8), let node = record.count(), let direction = record.byte(), let frame = record.rect() else { return }
                guard let element = record.target(self, node, previous(identity), true) else { return }
                element.adoptRustFrame(frame, direction: direction, rendered: true, measured: direction & 4 != 0)
                guard depth <= branch.count else { return }
                branch.removeLast(branch.count - depth)
                let level = branch.last?.level ?? 0
                element.adoptSlot(frame, under: branch.last?.element)
                branch.append((element, element.kind.isTransparent ? level : level + 1))
                if !visit(identity, element, level, path) { return }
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
        findTappable(query).map { automationTap($0) } == true
    }

    public func automationType(_ text: String, into id: String) -> Bool {
        element(withId: id).map { automationType(text, into: $0) } == true
    }

    package var automationElements: Element? { automationElements { _, _ in } }

    package func automationElements(keeping previous: (UInt64) -> Element? = { _ in nil }, _ visit: (UInt64, Element) -> Void) -> Element? {
        var root: Element?
        inspectElements(tree: true, keeping: previous) { identity, element in
            element.children = []
            if let parent = element.parent { parent.children.append(element) } else { root = element }
            visit(identity, element)
            return true
        }
        return root
    }

    func inspectElements(tree: Bool = false, keeping previous: (UInt64) -> Element? = { _ in nil }, _ visit: (UInt64, Element) -> Bool) {
        guard let session = rowSession else { return }
        if hasPendingUpdate { updateNow() }
        guard let page = session.handle, var reply = page.observe([.string("revision")]), let revision = reply.integer(8) else { return }
        session.document.inspect(tree, { page.observe($0) }, keeping: previous) { identity, element, _, _ in
            if element.kind.isScroll, let scroll = LoomPageScroll(page, named: element.style.id), scroll.identity == identity {
                (element.scrollOffset, element.contentSize) = (scroll.scrollOffset, scroll.contentSize)
            }
            let ref = LoomRowReference([page.id, revision, identity].map { .int(Int(truncatingIfNeeded: $0)) })
            if !tree { ref.parent = element.parent }
            element.renderObject = ref
            return visit(identity, element)
        }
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
        LoomDeveloperInput.performInternal { keyDown(with: event) }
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

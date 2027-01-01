import Foundation
import LoomCore

public extension LoomPageView {
    func visualStyle(ofElement id: String) -> ElementStyle? {
        if let view = self as? LoomView { return view.visualStyle(ofElement: id) }
        guard !id.isEmpty, let session = rowSession, var reply = session.handle?.observe([.string("style"), .string(id)]), let rows = reply.rows() else { return nil }
        return Element.detached(rows, vectors: session.document.vectors, contentOnly: false)?.element.style
    }

    @discardableResult
    func dispatchLink(_ link: String, id: String, directInput: Bool = true) -> Bool {
        if let view = self as? LoomView { return view.element(id: id).map { view.dispatchLink(link, on: $0, directInput: directInput) } ?? false }
        guard !id.isEmpty, let session = rowSession, var reply = session.handle?.observe([.string("lentRow"), .string(id)]),
              reply.integer(8) != nil, let node = reply.integer(4), reply.integer(4) != nil, let direction = reply.byte(), reply.rect() != nil,
              direction & 8 == 0 || reply.rect() != nil, let size = direction & 4 == 0 ? 0 : reply.count(), reply.slice(size) != nil,
              let element = reply.target(session.document, Int(node), nil, true), let action = element.style.onLink else { return false }
        session.perform(action: action, on: element, arguments: [.string(link)], directInput: directInput)
        return true
    }

    func element(withId id: String) -> Element? {
        if let view = self as? LoomView { return view.element(withId: id) }
        #if os(macOS) && !LOOM_PORTABLE
        return automationElements.flatMap { automationElement(id, in: $0) }
        #else
        return nil
        #endif
    }

    func elements(where match: (Element) -> Bool, limit: Int = 256) -> [Element] {
        if let view = self as? LoomView { return view.elements(where: match, limit: limit) }
        #if os(macOS) && !LOOM_PORTABLE
        return automationElements.map { RenderedInspection.elements(in: $0, limit: limit, where: match) } ?? []
        #else
        return []
        #endif
    }

    func rect(of element: Element) -> CGRect {
        (self as? LoomView)?.rect(of: element) ?? element.frame
    }

    func absoluteFrame(_ element: Element) -> CGRect {
        (self as? LoomView)?.absoluteFrame(element) ?? element.frame
    }

    func attachmentLayer(for element: Element) -> LoomPlatformLayer? {
        if let view = self as? LoomView { return view.attachmentLayer(for: element) }
        #if os(macOS) && !LOOM_PORTABLE
        if let page = self as? LoomMacPageView, let ref = element.renderObject as? LoomRowReference,
           let layers = page.namedLayers(target: .list(ref.handle)), layers.count == 1 { return layers[0] }
        #endif
        return element.style.id.isEmpty ? nil : attachmentLayer(id: element.style.id)
    }

    func deepestElement(at point: CGPoint, where match: (Element) -> Bool) -> Element? {
        if let view = self as? LoomView { return view.deepestElement(at: point, where: match) }
        #if os(macOS) && !LOOM_PORTABLE
        guard let root = automationElements else { return nil }
        if var hits = hitQuery("hitTargets", point) {
            var byId: [UInt64: Element] = [:]
            func collect(_ e: Element) {
                if let ref = e.renderObject as? LoomRowReference, let id = ref.handle.last?.asInt {
                    byId[UInt64(bitPattern: Int64(id))] = e
                }
                for child in e.children { collect(child) }
            }
            collect(root)
            while let id = hits.integer(8), hits.count() != nil, hits.double() != nil, hits.double() != nil {
                if let element = byId[id], !element.style.hidden, match(element) { return element }
            }
            return nil
        }
        return RenderedInspection.elements(in: root, limit: .max) { $0.frame.contains(point) && match($0) }.last
        #else
        return nil
        #endif
    }

    func scroll(_ element: Element, by dy: CGFloat) {
        if let view = self as? LoomView { return view.scroll(element, by: dy) }
        #if os(macOS) && !LOOM_PORTABLE
        guard let page = self as? LoomMacPageView,
              let owner = (element.renderObject as? LoomRowReference)?.handle.last ?? element.scrollInstance.map({ .int(Int(truncatingIfNeeded: $0)) }) else { return }
        _ = page.session.request([.string("scrollFlight"), owner, .double(dy), .bool(false)], observing: true)
        page.session.dirty = true
        page.needsLayout = true
        page.updateNow()
        #endif
    }
}

public extension LoomView {
    func visualStyle(ofElement id: String) -> ElementStyle? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, page.isLive, rustDeferredLayout { return page.style(of: id) }
        #endif
        return pageElement(id: id)?.style
    }

    func element(id: String) -> Element? {
        #if os(macOS) && !LOOM_PORTABLE
        if let page = rustPage, let field = page.inputField(id: id) {
            if rustDeferredLayout, !id.isEmpty, field.parent != nil { _ = page.lendRow([.string(id)]) }
            return field
        }
        if rustDeferredLayout, !id.isEmpty { return rustPage?.lendRow([.string(id)]) }
        if !id.isEmpty, rustPage?.excludesElement(id, built: true) == true { return nil }
        if LoomSwiftTrial.enabled { prepareInput(id: id) } else { wakeSwiftLayout(id: id) }
        return element(id: id, within: runtime.root)
        #else
        return element(id: id, within: runtime.root) ?? (id.isEmpty ? nil : pageSlots.mounts.values.first { $0.element.style.id == id }?.element)
        #endif
    }

    func element(id: String, within root: Element) -> Element? {
        #if os(macOS) && !LOOM_PORTABLE
        if rustDeferredLayout, root !== runtime.root, let page = rustPage, let key = page.lentIdentity(root) {
            return page.lendRow([.string(id), .int(Int(truncatingIfNeeded: key))])
        }
        #endif
        return LoomInputLookup.element(id: id, in: root)
    }

    func elements(where match: (Element) -> Bool, limit: Int = 256) -> [Element] { elements(in: nil, where: match, limit: limit) }
    func elements(in id: String?, where match: (Element) -> Bool, limit: Int = 256) -> [Element] {
        #if os(macOS) && !LOOM_PORTABLE
        if rustDeferredLayout, let page = rustPage, page.isLive {
            guard limit > 0 else { return [] }
            var elements: [Element] = []
            page.inspect(false, in: id) { element, _, _ in
                if match(element) { elements.append(element) }; return elements.count < limit
            }
            return elements
        }
        wakeSwiftLayout()
        #endif
        if let id { return element(id: id).map { RenderedInspection.elements(in: $0, limit: limit, where: match) } ?? [] }
        return RenderedInspection.elements(in: runtime.root, limit: limit, where: match)
    }
}

protocol InspectionOutlineLayer: LoomHostLayer {
    var borderColor: LoomColor? { get set }
    var backgroundColor: LoomColor? { get set }
}

enum RenderedInspection {
    typealias Group = (elements: [Element], border: LoomColor, fill: LoomColor?)

    static func elements(in root: Element, limit: Int, where match: (Element) -> Bool) -> [Element] {
        guard limit > 0 else { return [] }
        var out: [Element] = []
        func visit(_ element: Element) -> Bool {
            guard !element.style.hidden else { return false }
            if match(element) { out.append(element); if out.count == limit { return true } }
            return element.children.contains { element.hostsChosenAlternative($0) && visit($0) }
        }
        _ = visit(root)
        return out
    }

    static func childBounds(_ element: Element, frame: (Element) -> CGRect) -> CGRect? {
        guard element.kind.isTransparent else { return nil }
        var drawn = CGRect.null
        for child in element.layoutChildren { let rect = frame(child); if !rect.isEmpty { drawn = drawn.union(rect) } }
        return drawn.isNull ? nil : drawn
    }

    static func frame(_ element: Element, presentation: (LoomHostLayer) -> CGRect?) -> CGRect {
        if let drawn = childBounds(element, frame: { frame($0, presentation: presentation) }) { return drawn }
        if let layer = element.renderObject as? LoomHostLayer, let rect = presentation(layer),
           rect.width.isFinite, rect.height.isFinite, rect.minX.isFinite, rect.minY.isFinite { return rect }
        let laid = LoomFocusTraversal.absoluteFrame(element)
        var parent = element.parent
        while let ancestor = parent {
            if ancestor.renderObject is LoomHostLayer {
                let moved = frame(ancestor, presentation: presentation)
                let base = LoomFocusTraversal.absoluteFrame(ancestor)
                return laid.offsetBy(dx: moved.minX - base.minX, dy: moved.minY - base.minY)
            }
            parent = ancestor.parent
        }
        return laid
    }

    static func outline<Layer: InspectionOutlineLayer>(_ groups: [Group], layers: [Layer], frame: (Element) -> CGRect, makeLayer: () -> Layer) {
        var index = 0
        for group in groups {
            for element in group.elements {
                let rect = frame(element)
                guard rect.width > 0, rect.height > 0 else { continue }
                let layer = index < layers.count ? layers[index] : makeLayer()
                layer.isHidden = false
                layer.frame = rect.integral
                layer.borderColor = group.border
                layer.backgroundColor = group.fill
                index += 1
            }
        }
        for layer in layers.dropFirst(index) { layer.isHidden = true }
    }
}

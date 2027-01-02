import Foundation

package struct LoomBackdropStyle {
    package let backdrop: Value, mask: Value, pathData: String

    package init(backdrop: Value = .null, mask: Value = .null, pathData: String = "") {
        self.backdrop = backdrop
        self.mask = mask
        self.pathData = pathData
    }

    package init(_ s: borrowing Style) {
        self.init(backdrop: s.backdrop, mask: s.mask, pathData: s.pathData)
    }
}

extension Element {
    func actionLocals(_ action: Int32, _ arguments: [Value]) -> [Value] {
        if storedStyle.onTap == action, storedStyle.onChange != action, !storedStyle.tapPoint { return Array(locals) }
        return Array(locals) + arguments
    }

    package static func isBoxKey(_ key: PropKey) -> Bool {
        switch key {
        case .padding, .paddingH, .paddingV, .paddingTop, .paddingBottom, .paddingLeading, .paddingTrailing, .minWidth, .maxWidth, .minHeight, .maxHeight, .grow,
             .background, .cornerRadius, .mask, .preventsCapture, .borderColor, .borderWidth, .opacity, .shadow, .shadowStyle, .offsetX, .offsetY, .scale, .scaleX, .scaleY, .rotation, .blur: true
        default: false
        }
    }

    package static func hostedTarget(_ previous: Element?, node: Int32, locals: [Value], style: Style, font: FontSpec, foreground: ColorRef?, kind: NodeKind = .textField) -> Element {
        let field = previous ?? Element(node: node, kind: kind, locals: locals)
        field.updateStyle { s in
            s = style; s.font = font; s.foreground = foreground
        }
        if previous != nil { field.locals = locals }
        field.styleStamp &+= 1
        return field
    }

    package func take(_ next: Element) {
        let holder = next.parent
        styleStamp &+= 1; textLayout = nil; awaitsMeasure = true; hitFlags = next.hitFlags
        updateStyle { $0 = next.storedStyle }
        holder?.children = [self]
        parent = holder
        dirty = [.layout, .paint]
    }

    package func place(_ size: CGSize) {
        frame = CGRect(origin: .zero, size: size)
        (needsLayout, subtreeNeedsLayout) = (false, false)
    }

    package func adoptPageFrames(_ reader: inout LoomRustReader, ancestors: Bool = false, runtime: LoomRustSession? = nil, placed: Bool = false, pose: ((Element) -> Void)? = nil) -> Bool {
        guard reader.count() == Int(node), reader.byte() == kind.rawValue,
              let flags = reader.byte(), let choice = reader.count(), let frame = reader.rect() else { return false }
        adoptRustFrame(frame, direction: flags, choice: choice)
        if ancestors, style.disabled != (flags & 8 != 0) { updateStyle { $0.disabled = flags & 8 != 0 } }
        if hasExtendedStyle { pose?(self) }
        if ancestors { return reader.isAtEnd || parent?.adoptPageFrames(&reader, ancestors: true, pose: pose) == true }
        if flags & 4 != 0 {
            guard let content = reader.size(), let x = reader.double(), let y = reader.double(), let lead = reader.double() else { return false }
            if placed {
                guard let id = reader.integer(8) else { return false }
                scrollInstance = id
            }
            sticksToBottom = flags & 128 != 0
            contentSize = content; scrollOffset = CGPoint(x: x, y: y)
            contentLead = lead
        }
        if placed { (needsLayout, subtreeNeedsLayout, awaitsMeasure) = (false, false, flags & 16 == 0) }
        if flags & 32 != 0 {
            guard let shown = reader.count(), let keep = reader.count(), let offset = reader.double(), let reveal = reader.double() else { return false }
            pagerShown = Int(Int32(truncatingIfNeeded: shown))
            pagerKeep = Int(Int32(truncatingIfNeeded: keep))
            pagerOffset = offset
            revealAnimationFrom = reveal
        }
        if flags & 64 != 0 {
            guard let columns = reader.count() else { return false }
            if columns > 0, reader.slice(5 * 8) == nil { return false }
            gridColumns = columns
            guard let total = reader.double(),
                  let count = reader.count(), var positions = reader.slice(8 * count), var heights = reader.slice(8 * count),
                  let headers: [Int] = reader.items(minimum: 4, { $0.count() }) else { return false }
            if isLazy {
                guard count == rowCount, lazyState.adoptRows(count, positions: &positions, heights: &heights) else { return false }
                totalHeight = total
                sectionRows = headers
                offsetsValid = true
            }
        }
        if let runtime, flags & 8 != 0 {
            if placed {
                guard let id = reader.integer(8), let pins = reader.byte(),
                      let sticky: [Int32] = reader.items(minimum: 4, { $0.count().flatMap(Int32.init(exactly:)) }) else { return false }
                lazyState.stickyNodes = sticky
                lazyState.pageInstance = id
                if pins != 0 {
                    lazyState.headerPage = runtime.pageSession
                    lazyState.headerScroll = sequence(first: self, next: { $0.layoutParent }).first(where: { $0.kind.isScroll })
                    lazyState.headerOffset = lazyState.headerScroll?.scrollOffset.y ?? 0
                } else { lazyState.headerPage = nil }
            }
            guard let lo = reader.count(), let hi = reader.count(), lo <= hi, let pin = reader.count(),
                  let dy = reader.double(), let mixed = dy > 0 ? reader.byte() : 0, let count = reader.count() else { return false }
            renderedRange = isConcealed ? 0..<0 : lo..<hi
            headerPin = pin < rowCount ? (pin, CGFloat(dy), mixed != 0) : nil
            var indices: [Int] = []
            for _ in 0..<count {
                guard let index = reader.count() else { return false }
                indices.append(index)
            }
            for index in indices {
                let row = isLazy ? (index < rowCount ? lazyRows?[index] : nil) : children.indices.contains(index) ? children[index] : nil
                guard row?.adoptPageFrames(&reader, runtime: runtime, placed: placed) == true else { return false }
            }
            return true
        }
        return children.allSatisfy { $0.adoptPageFrames(&reader, runtime: runtime, placed: placed, pose: pose) }
    }

    package func adoptRustFrame(_ rect: CGRect, direction: UInt8, choice: Int? = nil, rendered: Bool? = nil, measured: Bool = false) {
        frame = rect
        storedDirection = (direction & 1 == 0 ? 0 : Element.directionRTL) | (direction & 2 == 0 ? 0 : Element.directionMirrored)
        if kind == .fits, let choice { fitsChoice = choice }
        guard let rendered else { return }
        self.rendered = rendered
        (needsLayout, subtreeNeedsLayout, awaitsMeasure) = (!measured, false, !measured)
    }

    package var styleCopy: Style { storedStyle }
    package func moveSlot(_ rect: CGRect, under above: Element?) { adoptSlot(rect, under: above); styleStamp &+= 1 }
    package func adoptSlot(_ rect: CGRect, under above: Element?) { frame = rect; rendered = true; parent = above }

    package static func slotAncestor(_ kind: NodeKind, _ rect: CGRect, corners: Value, path: Value = .null, radius: CGFloat, clips: Bool, opacity: CGFloat = 1, hidden: Bool = false) -> Element {
        let element = Element(node: 0, kind: kind)
        element.updateStyle { ($0.hidden, $0.clip, $0.corners, $0.cornerRadius, $0.opacity, $0.mask) = (hidden, clips, corners, radius, opacity, path == .null ? .null : .record(["path": path])) }
        element.frame = rect
        return element
    }

    package func adoptRustScroll(content: CGSize, size: CGSize, offset: CGPoint, lead: CGFloat = 0, preservingOverscroll: Bool = true) -> (moved: Bool, resized: Bool) {
        let bounce = preservingOverscroll && kind == .scroll ? overscroll : 0, old = (scrollOffset, contentSize)
        rendered = true; frame.size = size; contentSize = content; contentLead = lead
        scrollOffset = CGPoint(x: offset.x, y: kind == .scroll && LoomSystem.current == .mac ? offset.y + bounce : offset.y)
        if kind == .scroll { sticksToBottom = scrollOffset.y >= maxScrollOffset - 0.5 }; return (scrollOffset != old.0, contentSize != old.1)
    }
}

extension Style {
    mutating func action(_ key: PropKey, _ action: Int32) {
        switch key {
        case .onChange: self.onChange = action
        case .onMenu: self.onMenu = action
        case .onLink: self.onLink = action
        case .onTextAction: self.onTextAction = action
        case .onDrag: self.onDrag = action
        case .onMove: self.onMove = action
        case .onReveal: self.onReveal = action
        case .onLongPress: self.onLongPress = action
        case .onSwipe: self.onSwipe = action
        case .onRemove: self.onRemove = action
        case .onFocus: self.onFocus = action
        case .onHover: self.onHover = action
        case .onPage: self.onPage = action
        case .onDrop: self.onDrop = action
        case .onAccessibilityPress: self.onAccessibilityPress = action
        case .onDoubleTap: self.onDoubleTap = action
        case .onMagnify: self.onMagnify = action
        case .onRotate: self.onRotate = action
        case .onPress: self.onPress = action
        case .onScroll: self.onScroll = action
        case .onLook: self.onLook = action
        case .onScrub, .onDropHover, .onAppear, .onDisappear, .onAccessibilityAction, .onAccessibilityAdjust, .onZoom, .onZoomOut, .onFlight, .onChangeOf: break
        default: self.onTap = action
        }
    }
}

extension LoomRustReader {
    package mutating func target(_ document: Document, _ node: Int, _ previous: Element?, _ inspecting: Bool, locals given: [Value]? = nil, recycling: ((Int, NodeKind) -> Element?)? = nil) -> Element? {
        var style = Style()
        guard let locals = given ?? values(),
              let leaf = readLeaf(into: &style, keepsRounding: true, inspecting: inspecting, connecting: true) else { return nil }
        let old = previous.flatMap { $0.node == node && $0.kind == leaf.kind ? $0 : nil } ?? recycling?(node, leaf.kind)
        return Element.hostedTarget(old, node: Int32(node), locals: locals, style: style, font: leaf.font, foreground: leaf.foreground, kind: leaf.kind)
    }

    package mutating func readTree(_ document: Document, reusing prior: [Element?] = [], includesFrames: Bool = true, keepingChildren: Bool = false, recycling: ((Int, NodeKind) -> Element?)? = nil, visit: ((Element) -> Void)? = nil, pose: ((Element) -> Void)? = nil) -> Element? {
        var elements: [Element] = [], lists: [Value] = []
        while !self.isAtEnd {
            let previous = prior.indices.contains(elements.count) ? prior[elements.count] : nil
            guard let parent = elements.isEmpty && !includesFrames ? 0 : self.count(), elements.isEmpty || elements.indices.contains(parent), let node = self.count() else { return nil }
            let item: Element
            let hidden = previous?.storedStyle.hidden
            if node == UInt32.max {
                guard let previous else { return nil }
                item = previous
            } else {
                guard let kind = self.byte(), let direction = includesFrames ? self.byte() : 0, let choice = includesFrames ? self.count() : 0,
                      let rect = includesFrames ? self.rect() : .zero, let size = self.count(), var target = self.slice(size),
                      let locals = target.treeLocals(&lists), let fresh = target.target(document, node, previous, true, locals: locals, recycling: recycling), fresh.kind.rawValue == kind else { return nil }
                item = fresh
                if includesFrames { item.adoptRustFrame(rect, direction: direction, choice: choice, rendered: true) }
            }
            if keepingChildren {
                guard item === previous else { return nil }
                if hidden != item.storedStyle.hidden { item.forgetLayoutChildren() }
            } else {
                if item === previous {
                    item.dropLayoutChildren()
                    item.storedChildren.removeAll(keepingCapacity: true)
                }
                if !elements.isEmpty { item.attach(to: elements[parent]) }
            }
            visit?(item)
            if item.hasExtendedStyle { pose?(item) }
            elements.append(item)
        }
        return elements.first
    }

    package mutating func detached(contentOnly: Bool) -> [Element]? {
        var chain: [Element] = []
        while !isAtEnd {
            var style = Style()
            guard chain.count < 512, let kind = readStyle(into: &style, inspecting: !contentOnly || !chain.isEmpty, detached: true) else { return nil }
            let element = Element(node: 0, kind: kind)
            element.storedStyle = style
            if kind == .text || kind == .stepSlider || kind == .segments, style.layoutDirection == Style.rightToLeftDirection {
                element.storedDirection = Element.directionRTL
            }
            chain.last?.attach(to: element)
            chain.append(element)
        }
        return chain
    }

    private mutating func readStyle(into style: inout Style, inspecting: Bool, detached: Bool = false, keepsRounding: Bool = false, connecting: Bool = false) -> NodeKind? {
        guard let kind = byte().flatMap(NodeKind.init(rawValue:)), let own = propertyCount() else { return nil }
        for _ in 0 ..< own {
            guard let code = integer(2) else { return nil }
            if code == Self.hostEffects {
                guard let flags = byte(), (1...63).contains(flags) else { return nil }
                style.effects = flags
                continue
            }
            if code >= 0x4000 {
                guard let slot = value()?.asInt.flatMap(Int32.init(exactly:)), let key = PropKey(rawValue: UInt16(code & 0x3fff)) else { return nil }
                if connecting {
                    if code >= 0x8000 { style.action(key, slot) }
                    else if key == .binding { style.binding = slot }
                }
                continue
            }
            guard let key = PropKey(rawValue: UInt16(code)) else {
                if detached { return nil }
                if code == LoomNativeMotion.property { guard let motion = hostedMotion() else { return nil }; style.hostedMotion = StyleBox(motion); continue }
                guard skipValue() else { return nil }; continue
            }
            if !inspecting && Element.isBoxKey(key) && !(kind == .radialProgress && key == .background) {
                if detached {
                    guard value() != nil else { return nil }
                    continue
                }
                if kind != .searchField && kind != .textField && !(keepsRounding && key == .cornerRadius) && !(kind == .media && (key == .mask || key == .scaleX || key == .scaleY)) {
                    guard skipValue() else { return nil }
                    continue
                }
            }
            guard let v = value() else { return nil }
            if key == .binding { style.apply(.value, v); if kind == .text || kind == .textField || kind.isFieldInput { style.apply(.text, v) } }
            else { style.apply(key, v) }
        }
        return kind
    }

    package mutating func readLeaf(into style: inout Style, keepsRounding: Bool = false, inspecting: Bool = false, connecting: Bool = false) -> (kind: NodeKind, font: FontSpec, foreground: ColorRef?)? {
        guard let kind = readStyle(into: &style, inspecting: inspecting, keepsRounding: keepsRounding, connecting: connecting) else { return nil }
        var font = style.font, foreground = style.foreground
        while !isAtEnd {
            guard byte().flatMap(NodeKind.init(rawValue:)) != nil, let n = propertyCount() else { return nil }
            var ancFont = FontSpec(), ancFontSet = false, ancFg: ColorRef?
            for _ in 0 ..< n {
                guard let code = integer(2) else { return nil }
                if let key = PropKey(rawValue: UInt16(code)) { guard let v = value() else { return nil }; Style.applyInherited(key, v, font: &ancFont, fontSet: &ancFontSet, foreground: &ancFg) }
                else if !skipValue() { return nil }
            }
            if ancFontSet { font = font.merged(with: ancFont) }
            if foreground == nil { foreground = ancFg }
        }
        return (kind, font, foreground)
    }
}

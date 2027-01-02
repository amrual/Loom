import CLoomBridge
import Foundation
import LoomApp
import LoomBridge
import LoomCore

package struct LoomCopiedPiece {
    let instance: Int, range: NSRange, startsLine: Bool
}

#if !LOOM_PORTABLE
import LoomCoreAnimationCA
package extension LoomMacPageView {
    var isRevealActive: Bool { (reveal?.flags ?? 0) & 2 != 0 }
    var isRevealOpen: Bool { (reveal?.flags ?? 0) & 4 != 0 }
    var isTrackingReveal: Bool { (reveal?.flags ?? 0) & 8 != 0 }

    @discardableResult func pointer(_ kind: Int, at place: CGPoint, window point: CGPoint, flags: UInt, _ extra: [LoomApp.Value]) -> Bool {
        guard page?.closed == false else { return false }
        let p = kind == 3 && !bounds.contains(place) ? CGPoint(x: bounds.midX, y: bounds.midY) : place
        let input: [LoomApp.Value] = kind == 7 ? [.int(kind)] : [.int(kind), .double(p.x), .double(p.y)] + extra
        let preferred = kind == 2 ? pointerCursor?(p) : nil
        guard let answer = session.pointer(input, window: point, flags: flags, time: Date().timeIntervalSince1970, threshold: dragThreshold) else {
            page?.sourceFailed(PageFailure(.refused, .action))
            return true
        }
        if kind < 2 || kind == 7 { held?.cancel(); held = nil }
        if answer.hold >= 0 {
            let work = DispatchWorkItem { [weak self] in
                guard let self, held != nil, let window else { return }
                let cursor = windowPress == nil ? point : window.mouseLocationOutsideOfEventStream, local = convert(cursor, from: nil)
                let check: [LoomApp.Value] = windowPress == nil ? [.int(12), .bool(true)] : [.int(12), .double(local.x), .double(local.y), .bool(pressReachesWindow(cursor))]
                if session.pointer(check, window: cursor, flags: flags, time: Date().timeIntervalSince1970)?.changed == true { needsLayout = true }
            }
            held = work
            LoomPlatformView.scheduleLongPressWork(answer.hold, work)
        }
        if kind == 0 { windowPress = answer.flags & 16 == 0 ? nil : window?.frame.origin }
        if answer.flags & 1 != 0 {
            if answer.flags & 32 != 0 {
                send([.int(16), .null, .double(p.x), .double(p.y), kind == 0 ? extra.first ?? .int(1) : .int(1), .bool(LoomModifierFlags(rawValue: flags).contains(.shift))])
            }
            if preservesPointerFocus?(p) == true { guardTyping(focused: nil) } else { takeFocus() }
        }
        if reveal != nil || (kind == 3 && extra.first != .double(0) && answer.changed) { noteReveal() }
        let cursor = preferred ?? LoomHostCursor.named(answer.cursor)
        if let cursor { cursor.set() } else if showsHostCursor { LoomPlatformCursor.arrow.set() }
        showsHostCursor = cursor != nil
        if answer.changed { needsLayout = true }
        var uncovered = answer.glass
        if kind == 1, answer.flags & 64 == 0, let name = uncovered.text() { text.hostRegistry.entry(name)?.layout.onSpoilerReveal?() }
        return answer.flags & 4 != 0
    }

    func dropReveal() {
        for entry in rowIcons.values { entry.icon.setPlaying(false) }
        rowIcons.removeAll()
        if reveal != nil { reveal = nil; onRevealChange?(nil) }
    }
    func noteReveal() {
        guard var reply = session.handle?.observe([.string("openRow"), .bool(makeRevealIcon != nil)]),
              let flags = reply.byte(), flags & 1 != 0, let id = reply.text() else { dropReveal(); return }
        if flags & 16 != 0 { tickReveal() }
        if let icons = LoomRevealIcon.buttons(&reply, makeRevealIcon, text.scale, &rowIcons, &rowIconSerial) {
            if session.accept([.string("rowIcons"), .list(icons)]) != nil { needsLayout = true }
        }
        let previous = reveal?.id
        reveal = (flags, id)
        if previous != id { onRevealChange?(id) }
        guard flags & 10 == 2, var rest = session.handle?.observe([.string("rowSettles")]), let start = rest.double(), let duration = rest.double(), start + duration > rowsRest else { return }
        rowsRest = start + duration
        DispatchQueue.main.asyncAfter(deadline: .now() + max(0, rowsRest - Date().timeIntervalSince1970)) { [weak self] in self?.needsLayout = true }
    }
    func closeReveal(animated: Bool) {
        guard reveal != nil, session.accept([.string("closeRows"), .double(Date().timeIntervalSince1970), .bool(animated && !reducedMotion), .bool(false)]) != nil else { return }
        noteReveal()
        needsLayout = true
    }

    @discardableResult func send(_ event: [LoomApp.Value], editor: LoomApp.Value? = nil) -> Bool {
        guard page?.closed == false, var reply = session.input(event, surface: surface, editor: editor, copies: putText, telling: secretInputs.isEmpty ? nil : tellSecrets),
              let flags = reply.byte() else { return false }
        needsLayout = true
        guardTyping(focused: nil)
        if flags & 64 != 0 { beep() }
        return flags & 1 != 0
    }

    private func tellSecrets(_ reply: LoomRustReader) {
        var reply = reply
        guard let flags = reply.byte(), flags & 32 != 0 else { return }
        if flags & 2 != 0 { _ = reply.text() }
        if flags & 4 != 0 { _ = (reply.count(), reply.text()) }
        if flags & 128 != 0 { _ = (reply.text(), reply.text()) }
        for _ in 0..<(reply.count() ?? 0) {
            guard reply.count() != nil, let kind = reply.byte(), let value = reply.value() else { return }
            if kind == 5, case let .record(told) = value, let name = told["name"]?.asString { secretInputs[name]?.field.onSubmit?(told["text"]?.asString ?? "") }
        }
    }

    var editing: (id: LoomApp.Value, field: UInt64, body: LoomRustReader)? {
        guard page?.closed == false, let handle = session.handle, var reply = handle.observe([.string("editing")]),
              let lease = reply.integer(8), let size = reply.count(), size > 48, let field = reply.integer(8) else { return nil }
        return (.list([handle.id, field, lease].map { .int(Int(truncatingIfNeeded: $0)) }), field, reply)
    }

    @discardableResult func command(_ name: String, pasting: () -> String?) -> Bool {
        guard let edit = editing else {
            guard name == "copy:", let (text, pieces) = pageSelection() else { return false }
            copySelection(text, pieces)
            return true
        }
        switch name {
        case "insertTab:", "insertBacktab:": return traverse(forward: name == "insertTab:")
        case "paste:", "pasteAsPlainText:":
            guard let text = pasting() else { return false }
            return send([.int(13), .string(text)], editor: edit.id)
        default:
            return send([.int(11), .string(""), .string(name), .int(0)], editor: edit.id)
        }
    }

    func pageSelection() -> (text: String, pieces: [LoomCopiedPiece])? {
        guard var reply = session.handle?.observe([.string("selectionCopy")]), let text = reply.text(), let count = reply.count() else { return nil }
        var pieces: [LoomCopiedPiece] = []
        for _ in 0..<count {
            guard let instance = reply.count(), let start = reply.count(), let length = reply.count(), let breaks = reply.byte() else { return nil }
            pieces.append(LoomCopiedPiece(instance: instance, range: NSRange(location: start, length: length), startsLine: breaks != 0))
        }
        return (text, pieces)
    }

    func edit(_ raw: Any, _ range: NSRange, marking selected: NSRange? = nil) {
        defer { if selected == nil { composition = nil } }
        guard let text = raw as? String ?? (raw as? NSAttributedString)?.string, let id = editing?.id,
              composition == nil || composition == id else { composition = nil; return }
        var input: [LoomApp.Value] = [.int(selected == nil ? 12 : 14), .string(text)]
        if let range = Range(range) { input += [.int(range.lowerBound), .int(range.upperBound)] }
        if let selected, let span = Range(selected) { input += [.int(span.lowerBound), .int(span.upperBound)] }
        guard send(input, editor: id) else { return }
        if selected != nil { composition = id } else if range.location == NSNotFound { substitute(after: text) }
    }

    func change(to next: Page, _ opening: LoomRustSession) {
        opening.actionTimerClock = session.actionTimerClock
        held?.cancel()
        (held, windowPress) = (nil, nil)
        for element in slots.mounts.values.map(\.element) where element.kind == .media {
            guard let control = element.renderObject as? LoomNativeControl, !(control is LoomChildDocumentControl) else { continue }
            element.renderObject = nil
            reusableMedia[element.style.image, default: []].append(control)
        }
        session.delegate = nil
        page?.close()
        (page, session) = (next, opening)
    }

    func surface(flags platform: Int, isRightToLeft: Bool, insets: (top: CGFloat, bottom: CGFloat)?, resources: Int, hostsFields: Bool, showsFields: Bool, fieldInset: CGFloat) -> [LoomApp.Value] {
        var flags = 16 | 16777216 | (1 << 25) | platform
        if text.theme.isDark { flags |= 1 }
        if isRightToLeft { flags |= 2 }
        if reducedMotion { flags |= 4 }
        if hostsFields { flags |= 128 }
        if window?.isKeyWindow == false { flags |= 1 << 26 }
        var values: [LoomApp.Value] = [.double(bounds.width), .double(bounds.height), .double(session.windowClock?.now() ?? Date().timeIntervalSince1970), .int(1),
                                       .double(text.scale), .int(flags), .double(1), .int((text.theme.identity &+ resources) & Int.max)]
        values += [insets.map { .double($0.top) } ?? .null, insets.map { .double($0.bottom) } ?? .null, .list([]),
                   .list([.double(showsFields ? -2 : fieldInset), .bool(showsFields)])]
        if let style = LoomScrollIndicator.pageStyle(dark: text.theme.isDark) { values += [.null, .null, style] }
        return values
    }

    func hostSlots(_ show: (LoomNativeControl, LoomPageSlots.Mount, CGRect, CGRect?, _ isNew: Bool) -> (level: Int, clips: [ObjectIdentifier])?) -> [(rank: Int, view: LoomPlatformView)]? {
        var hosted: [(rank: Int, view: LoomPlatformView)] = [], shown = placed
        placed.removeAll(keepingCapacity: true)
        for (id, mount) in slots.mounts {
            let element = mount.element
            guard page?.closed == false else { return nil }
            if element.renderObject is LoomHostedLayer { continue }
            let isField = element.kind == .textField
            let existing = element.renderObject as? LoomNativeControl
            if existing == nil, releasedNatives.contains(element) { continue }
            weak var made: LoomNativeControl?
            guard let control = existing ?? (isField ? nil : pendingChildViews.take(for: element, id: id) ?? makeChildDocumentControl(element.slot) ?? reusableMedia[element.style.image]?.popLast()) ?? (isField ? makeHostField : media)?(element.slot, { [weak self] value in
                guard let self, let made, let element = slots.mounts.values.first(where: { $0.element.renderObject === made })?.element else { return }
                if element.kind == .textField {
                    LoomNativeControlChange.apply(value, to: element, in: session) { _ in [] }
                } else if let change = element.style.onChange {
                    session.perform(action: change, on: element, arguments: [value], directInput: true)
                }
            }) else { continue }
            guard page?.closed == false else { return nil }
            if existing == nil, let input = control as? LoomNativeTextInput {
                input.onSubmit = { [weak self, weak element] text in
                    guard let self, let element, element.renderObject != nil else { return }
                    LoomNativeControlChange.submit(text, of: element, in: session, field: secretInputs[element.style.secretField]?.field)
                }
            }
            if existing == nil, let player = control as? LoomMediaPlaybackControl {
                player.onPlaybackEvent = { [weak self, weak player] event in
                    guard let self, let player, page?.closed == false, let element = slots.mounts.values.first(where: { $0.element.renderObject === player })?.element,
                          let change = element.style.onChange else { return }
                    session.perform(action: change, on: element, arguments: [event])
                }
            }
            made = control
            element.renderObject = control
            let place = element.frame, before = shown.removeValue(forKey: id), last = existing == nil ? nil : before
            let stamp = LoomHostedStamp(style: element.styleStamp, theme: text.theme.identity, size: isField ? .zero : place.size)
            if control.view.superview !== self, !(control.view.superview is LoomPresentationHost) { addSubview(control.view) }
            if last?.stamp != stamp { control.update(element.slot, theme: text.theme, animated: existing != nil && !isField) }
            guard page?.closed == false, element.renderObject === control else { return nil }
            let view = control.view, frame = control.frame(for: place)
            guard let (level, clips) = show(control, mount, frame, last?.frame, before == nil) else { continue }
            placed[id] = (stamp, frame, clips)
            hosted.append((level << 32 + mount.rank, view))
        }
        return hosted
    }
}
#endif

package extension LoomRustSession {
    static func holding(_ document: Document, _ context: LoomUIContext, _ values: [String: LoomApp.Value], _ text: TextSystem, _ trust: LoomTrust,
                        replacing old: LoomRustSession? = nil) -> LoomRustSession {
        let environment = ContextEnvironment(context)
        environment.textSystem = text
        return LoomRustSession(document: document, environment: environment, initialState: values,
                               lazy: context.virtualizesLists, libraries: context.libraries, trust: trust,
                               maximumElements: trust == .app && context.sandboxHost == nil ? LoomRuntimeLimits.elements : context.maximumElements,
                               imageSizes: { [weak text] in text?.naturalImageSize($0) }, text: text, pageRules: context.pageRules, mode: .direct, replacing: old)
    }

    func input(_ event: [Value], surface: [Value], editor: Value?, copies: (String) -> Void, documentAsked: Bool = false, telling: ((LoomRustReader) -> Void)? = nil) -> LoomRustReader? {
        guard let handle else { return nil }
        let place: [Value] = [.double(0), .double(0), .int(documentAsked ? 1 << 30 : 0), .bool(true)] + (editor.map { [$0] } ?? [])
        let packet = LoomRustPacket(.list([.list(surface), .list([]), .list(place), .list([.list(event)])])).bytes
        guard var data = try? handle.use({ loom_page_input($0, packet, packet.count) }).bytes(), data.count > 4 else { return nil }
        if data[4] & 2 != 0, case var copied = LoomRustReader(data, start: 5), let text = copied.text() { copies(text) }
        telling?(LoomRustReader(data, start: 4))
        return acceptInput(&data, events: [event]) ? LoomRustReader(data, start: 4) : nil
    }

    func pointer(_ input: [Value], window: CGPoint, flags: UInt, time: Double, threshold: Double = LoomPressTravel.dragThreshold, age: Double = 0, external: Bool = false, opening: ((inout LoomRustReader, () -> [Int]?) -> [Int]?)? = nil) -> (changed: Bool, flags: UInt8, cursor: String, hold: Double, bar: Int, glass: LoomRustReader, link: String?, drag: String?, dragged: UInt64?)? {
        var result: (changed: Bool, flags: UInt8, cursor: String, hold: Double, bar: Int, glass: LoomRustReader, link: String?, drag: String?, dragged: UInt64?)?
        _ = accept([.string(opening == nil ? "pointer" : "pointerDown"), .list(input), .double(window.x), .double(window.y), .int(Int(flags)), .double(time), .bool(LoomPlatformView.buttonPointer), .double(threshold), .double(age), .bool(external)], opening: opening) {
            if let changed = $0.byte(), let flags = $0.byte(), let cursor = $0.text(), let hold = $0.double(), let bar = $0.count() {
                let dragged = changed & 8 != 0 ? $0.integer(8) : nil
                var rest = $0
                if changed & 2 != 0, flags & 64 != 0 { _ = (rest.integer(8), rest.count()) }
                result = (changed & 1 != 0, flags, cursor, hold, bar, $0, changed & 2 != 0 ? rest.text() : nil, changed & 4 != 0 ? rest.text() : nil, dragged)
            }
        }
        if result?.changed == true { dirty = true }
        return result
    }
}

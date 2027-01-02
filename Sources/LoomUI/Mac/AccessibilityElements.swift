import AppKit
import LoomBridge
import LoomCore

struct LoomSpokenRights {
    var press: UInt8 = 0, adjust = false, menu = false, focus = false, reveal = false, unclipped = false, link = false
    var selected: Bool? = false
}

struct LoomSpokenSegment {
    var title = "", frame = CGRect.zero, present = false, hit = false, selected = false, press = false, menu = false
}

struct LoomSpokenItem {
    let page: UInt64, identity: UInt64, revision: UInt64, instance: UInt32
    let frame: CGRect?, clip: CGRect?
    let focused: Bool, shown: Bool, sensitive: Bool, secret: Bool, search: Bool, rights: LoomSpokenRights, commands: [(kind: UInt8, name: String)]
    var sized: Bool { frame.map { $0.width > 0 && $0.height > 0 } == true }

    func rect(clipped: Bool, in bounds: CGRect, part: CGRect? = nil) -> CGRect? {
        guard let base = frame else { return nil }
        let hasPart = part.map { $0.width > 0 && $0.height > 0 } == true
        let rect: CGRect
        if hasPart, let part {
            rect = part.offsetBy(dx: base.minX, dy: base.minY)
        } else {
            guard base.width > 0 && base.height > 0 else { return nil }
            rect = base
        }
        if !clipped && !hasPart { return rect }
        let within = clip.map { Self.intersect(rect, $0) } ?? rect
        guard let within, let shown = Self.intersect(within, bounds) else { return nil }
        return clipped ? shown : rect
    }

    private static func intersect(_ a: CGRect, _ b: CGRect) -> CGRect? {
        let x = max(a.minX, b.minX), y = max(a.minY, b.minY)
        let w = min(a.maxX, b.maxX) - x, h = min(a.maxY, b.maxY) - y
        return w > 0 && h > 0 ? CGRect(x: x, y: y, width: w, height: h) : nil
    }

    static func read(_ reader: inout LoomRustReader, _ page: UInt64, _ revision: UInt64, _ sensitive: Bool, _ recital: LoomRecital)
        -> (UInt64, Int, LoomAccessibilityInfo, Self, [LoomSpokenSegment], [LoomAccessibilityElement.Link])? {
        guard let node = reader.integer(4),
              let identity = reader.integer(8), let index = reader.count(), let parent = reader.count(), let role = reader.byte().flatMap(LoomAccessibilityRole.init(rawValue:)),
              let enabled = reader.byte(), let focused = reader.byte(), let kinds = reader.byte() else { return nil }
        var frame: CGRect?, clip: CGRect?
        if kinds & 8 != 0 {
            guard let read = reader.rect() else { return nil }
            frame = read
            if kinds & 16 != 0 {
                guard let read = reader.rect() else { return nil }
                clip = read
            }
        }
        guard let help = reader.text(), let label = reader.text(), let type = reader.byte() else { return nil }
        let value: LoomAccessibilityValue?
        switch type {
        case 0: value = nil
        case 1: value = reader.text().map { .text(recital.said($0)) }
        case 2: value = reader.double().map(LoomAccessibilityValue.number)
        case 3, 4: value = .state(type == 4)
        default: return nil
        }
        let info = LoomAccessibilityInfo(role: role, label: recital.said(label), value: value, help: help.isEmpty ? nil : recital.said(help), enabled: enabled != 0)
        guard let press = reader.byte(), let flags = reader.byte(),
              let commands = reader.items(minimum: 5, { entry -> (kind: UInt8, name: String)? in
                  guard let kind = entry.byte(), let name = entry.text() else { return nil }
                  return (kind, name)
              }),
              let count = reader.count() else { return nil }
        let rights = LoomSpokenRights(press: press, adjust: flags & 1 != 0, menu: flags & 2 != 0, focus: flags & 4 != 0, reveal: flags & 8 != 0,
                                      unclipped: flags & 16 != 0, link: kinds & 1 != 0, selected: flags & 32 != 0 ? flags & 64 != 0 : nil)
        var tabs: [LoomSpokenSegment] = [], links: [LoomAccessibilityElement.Link] = []
        for _ in 0..<count {
            guard let title = reader.text() else { return nil }
            if kinds & 2 == 0 {
                guard let target = reader.text(), let start = reader.count(), let length = reader.count() else { return nil }
                links.append((title, target, NSRange(location: start, length: length)))
            } else if let state = reader.byte(), let frame = reader.rect() {
                tabs.append(.init(title: title, frame: frame, present: true, hit: state & 1 != 0, selected: state & 2 != 0, press: state & 4 != 0, menu: state & 8 != 0))
            } else { return nil }
        }
        return (node, parent, info, .init(page: page, identity: identity, revision: revision, instance: UInt32(index), frame: frame, clip: clip, focused: focused != 0, shown: kinds & 4 != 0, sensitive: sensitive, secret: kinds & 32 != 0, search: kinds & 64 != 0, rights: rights, commands: commands), tabs, links)
    }
}

private extension LoomSpokenItem {
    func perform(in session: LoomRustSession, _ index: Int, named: Bool = false, part: UInt32 = 0) -> Bool {
        session.access(page, revision: revision, part: part, command: named ? 15 : 16,
                       arguments: [.int(Int(truncatingIfNeeded: identity)), .bool(sensitive), .int(index)])
    }
}

extension LoomMacPageView {
    private func hostedView(_ item: LoomSpokenItem) -> NSView? { (slots.mounts[item.identity]?.element.renderObject as? LoomNativeControl)?.view }

    private func spoken(at point: CGPoint?) -> [Any] {
        guard !isHiddenOrHasHiddenAncestor, let handle = session.handle else { return [] }
        let page = handle.id, sensitive = Self.readsSensitive(), box = visibleRect
        guard var reader = handle.observe([.string("accessTree"), .bool(sensitive), .double(box.minX), .double(box.minY), .double(box.width), .double(box.height),
                                           .double(0), .null, point.map { .double($0.x) } ?? .null, point.map { .double($0.y) } ?? .null, .null, .list([]), .list([])]) else { return [] }
        guard let count = reader.count(), let hit = reader.count(), let revision = reader.integer(8) else { return [] }
        let recital = LoomRecital()
        var nodes: [LoomAccessibilityElement] = [], roots: [Any] = [], held: [LoomSpokenPart: LoomAccessibilityElement] = [:], hitTab: LoomAccessibilityElement?
        func part(_ item: LoomSpokenItem, _ index: UInt32, _ info: LoomAccessibilityInfo) -> LoomAccessibilityElement {
            let key = LoomSpokenPart(identity: item.identity, index: index), part = spokenParts[key] ?? LoomAccessibilityElement()
            (part.direct, part.rustInfo, part.rustItem, part.link, part.segment, part.spokenLink, part.groupChildren) = (self, info, item, nil, nil, nil, nil)
            held[key] = part
            return part
        }
        for _ in 0..<count {
            guard let (_, parent, info, item, tabs, links) = LoomSpokenItem.read(&reader, page, revision, sensitive, recital) else { return [] }
            let child = part(item, 0, info), group = nodes.indices.contains(parent) ? nodes[parent] : nil
            var parts: [LoomAccessibilityElement] = []
            for (index, link) in links.enumerated() {
                parts.append(part(item, UInt32(index + 1), LoomAccessibilityInfo(role: .link, label: link.text, enabled: info.enabled)))
                (parts[index].link, parts[index].spokenLink) = (link, (item, UInt32(index + 1)))
            }
            for (index, tab) in tabs.enumerated() {
                parts.append(part(item, UInt32(index + 1), LoomAccessibilityInfo(role: .radioButton, label: tab.title, value: .state(tab.selected), enabled: tab.press)))
                (parts[index].segment, parts[index].spokenLink) = (tab, (item, UInt32(index)))
                if tab.hit { hitTab = parts[index] }
            }
            let joins = !tabs.isEmpty && group?.rustInfo?.role == .tabGroup, owner = joins ? group : child
            for part in parts { part.setAccessibilityParent(owner) }
            if !joins, !parts.isEmpty { child.groupChildren = parts }
            child.setAccessibilityParent(group ?? self)
            let shown: [Any] = joins ? parts : hostedView(item).map { NSAccessibility.unignoredChildren(from: [$0]) } ?? [child]
            if let group { group.groupChildren = (group.groupChildren ?? []) + shown } else { roots += shown }
            nodes.append(child)
        }
        guard reader.isAtEnd else { return [] }
        if point != nil { return hitTab.map { [$0] } ?? (nodes.indices.contains(hit) ? [nodes[hit]] : []) }
        for (key, part) in spokenParts where held[key] == nil { part.silence() }
        (spokenParts, spokenRevision) = (held, revision)
        return roots
    }

    fileprivate func refreshSpoken() {
        guard session.handle?.id != nil, var reply = session.handle?.observe([.string("revision")]), reply.integer(8) != spokenRevision else { return }
        _ = spoken(at: nil)
    }

    fileprivate func openMenu(at point: CGPoint) -> Bool {
        guard let window, let event = NSEvent.mouseEvent(with: .rightMouseDown, location: convert(point, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                         windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) else { return false }
        rightMouseDown(with: event)
        return true
    }

    private var hostedList: LoomHostedAccessibilityList? { !usesAppKitAccessibility && documentTextInput == nil ? hostedAccessibilityList.flatMap { $0.isEnabled() ? $0 : nil } : nil }
    private var defaultAccessibilityChildren: [Any]? { hostedList?.children ?? (usesAppKitAccessibility || documentTextInput != nil ? super.accessibilityChildren() : spoken(at: nil)) }
    package override func accessibilityChildren() -> [Any]? { if hiddenFromAccessibility { return [] }; if let hostAccessibilityChildren { return hostAccessibilityChildren({ self.defaultAccessibilityChildren }) }; return defaultAccessibilityChildren }
    package override func isAccessibilityElement() -> Bool { !hiddenFromAccessibility && (hostedList != nil || super.isAccessibilityElement()) }
    package override func accessibilityRole() -> NSAccessibility.Role? { hostedList == nil ? super.accessibilityRole() : .list }
    package override func accessibilityRows() -> [Any]? { hostedList?.spokenRows ?? super.accessibilityRows() }
    package override func accessibilityVisibleRows() -> [Any]? { hostedList?.spokenRows ?? super.accessibilityVisibleRows() }
    package override func accessibilitySelectedRows() -> [Any]? { hostedList == nil ? super.accessibilitySelectedRows() : [] }
    package override func accessibilityParent() -> Any? { documentTextInput == nil && hostedAccessibilityList?.isEnabled() == false ? nil : super.accessibilityParent() }
    package override func accessibilityHitTest(_ point: NSPoint) -> Any? {
        if let hostAccessibilityHitTest { return hostAccessibilityHitTest(point) { defaultAccessibilityHitTest(point) } }
        return defaultAccessibilityHitTest(point)
    }
    private func defaultAccessibilityHitTest(_ point: NSPoint) -> Any? {
        guard !usesAppKitAccessibility, documentTextInput == nil else { return super.accessibilityHitTest(point) }
        if let target = hostedList?.supplementary(at: point) { return target }
        guard let window, let node = spoken(at: convert(window.convertPoint(fromScreen: point), from: nil)).first as? LoomAccessibilityElement else { return hostedList == nil ? nil : self }
        if let item = node.rustItem, let view = hostedView(item) { return view.accessibilityHitTest(point) }
        return (node.groupChildren as? [LoomAccessibilityElement])?.first { $0.link != nil && $0.hitTestFrame().contains(point) } ?? node
    }
    package override var accessibilityFocusedUIElement: Any? {
        guard !usesAppKitAccessibility, documentTextInput == nil, window?.firstResponder === self else { return super.accessibilityFocusedUIElement }
        refreshSpoken()
        return spokenParts.values.first { $0.spokenLink == nil && $0.rustItem?.focused == true } ?? super.accessibilityFocusedUIElement
    }
    func announceFocus() {
        guard !spokenParts.isEmpty, let focused = accessibilityFocusedUIElement as? LoomAccessibilityElement else { return }
        NSAccessibility.post(element: focused, notification: .focusedUIElementChanged)
    }
}

struct LoomSpokenPart: Hashable { let identity: UInt64, index: UInt32 }

final class LoomAccessibilityElement: NSAccessibilityElement {
    weak var direct: LoomMacPageView?
    var rustInfo: LoomAccessibilityInfo?, rustItem: LoomSpokenItem?
    typealias Link = (text: String, target: String, range: NSRange)
    var link: Link?, spokenLink: (item: LoomSpokenItem, part: UInt32)?, segment: LoomSpokenSegment?
    var groupChildren: [Any]?

    func silence() { (direct, rustInfo, rustItem, groupChildren) = (nil, nil, nil, nil) }

    private var spokenItem: LoomSpokenItem? {
        direct?.refreshSpoken()
        guard let rustItem, direct?.session.handle?.id == rustItem.page, !rustItem.sensitive || LoomMacPageView.readsSensitive() else { return nil }
        return rustItem
    }

    private var info: LoomAccessibilityInfo? { spokenItem == nil ? nil : rustInfo }

    override func accessibilityRole() -> NSAccessibility.Role? { info?.role.native ?? .unknown }
    override func accessibilityLabel() -> String? { info?.label }
    override func accessibilityValue() -> Any? { info?.value?.native }
    override func accessibilitySubrole() -> NSAccessibility.Subrole? {
        if info?.role == .textField, let item = spokenItem {
            if item.secret { return .secureTextField }
            if item.search { return .searchField }
        }
        return super.accessibilitySubrole()
    }
    override func accessibilityHelp() -> String? { info?.help }
    override func isAccessibilityEnabled() -> Bool { info?.enabled ?? false }

    private var spokenRights: LoomSpokenRights { spokenItem?.rights ?? .init() }

    override func isAccessibilitySelected() -> Bool { segment?.selected ?? spokenRights.selected ?? super.isAccessibilitySelected() }

    override func accessibilityFrame() -> NSRect { frame(forHit: false) }
    func hitTestFrame() -> NSRect { frame(forHit: true) }

    private func pageRect(clipped: Bool) -> CGRect? {
        guard let item = spokenItem, let direct else { return nil }
        var part = segment?.frame
        if let link {
            guard var reply = direct.session.handle?.observe([.string("linkFrame"), .int(Int(truncatingIfNeeded: item.revision)),
                .int(Int(item.instance)), .int(link.range.location), .int(NSMaxRange(link.range))]),
                  let box = reply.rect(), !box.isEmpty else { return nil }
            part = box
        }
        return item.rect(clipped: clipped || !item.rights.unclipped, in: direct.visibleRect, part: part)
    }

    private func frame(forHit hit: Bool) -> NSRect {
        guard let direct, let window = direct.window, let rect = pageRect(clipped: hit) else { return .zero }
        return window.convertToScreen(direct.convert(rect, to: nil))
    }

    override func accessibilityChildren() -> [Any]? {
        direct?.refreshSpoken()
        return groupChildren
    }

    private var typedInto: LoomMacPageView? {
        guard link == nil, segment == nil, spokenLink == nil, let item = spokenItem, item.focused, let direct, direct.selectedRange().location != NSNotFound else { return nil }
        return direct
    }
    private var typedText: NSString? { typedInto.map { _ in (accessibilityValue() as? String ?? "") as NSString } }

    override func accessibilityNumberOfCharacters() -> Int { typedText?.length ?? super.accessibilityNumberOfCharacters() }
    override func accessibilitySelectedTextRange() -> NSRange { typedInto?.selectedRange() ?? super.accessibilitySelectedTextRange() }
    override func accessibilitySelectedText() -> String? { typedInto.map { accessibilityString(for: $0.selectedRange()) ?? "" } ?? super.accessibilitySelectedText() }
    override func accessibilityString(for range: NSRange) -> String? {
        guard let typedText else { return super.accessibilityString(for: range) }
        return range.location >= 0 && range.length >= 0 && NSMaxRange(range) <= typedText.length ? typedText.substring(with: range) : nil
    }
    override func accessibilityFrame(for range: NSRange) -> NSRect { typedInto?.firstRect(forCharacterRange: range, actualRange: nil) ?? super.accessibilityFrame(for: range) }
    override func accessibilityVisibleCharacterRange() -> NSRange {
        guard let typedInto else { return super.accessibilityVisibleCharacterRange() }
        let shown = hitTestFrame()
        let ends = [NSPoint(x: shown.minX + 1, y: shown.maxY - 1), NSPoint(x: shown.maxX - 1, y: shown.minY + 1)].map(typedInto.characterIndex(for:))
        return ends.contains(NSNotFound) || ends[0] > ends[1] ? NSRange(location: 0, length: 0) : NSRange(location: ends[0], length: ends[1] - ends[0])
    }
    override func accessibilityInsertionPointLineNumber() -> Int { typedInto.map { accessibilityLine(for: $0.selectedRange().location) } ?? super.accessibilityInsertionPointLineNumber() }
    override func accessibilityLine(for index: Int) -> Int {
        guard let typedText else { return super.accessibilityLine(for: index) }
        return typedText.substring(to: min(max(0, index), typedText.length)).utf16.count { $0 == 10 }
    }
    override func accessibilityRange(forLine line: Int) -> NSRange {
        guard let typedText else { return super.accessibilityRange(forLine: line) }
        var (start, rest) = (0, line)
        while rest > 0, start < typedText.length { (start, rest) = (NSMaxRange(typedText.lineRange(for: NSRange(location: start, length: 0))), rest - 1) }
        return rest > 0 ? NSRange(location: NSNotFound, length: 0) : typedText.lineRange(for: NSRange(location: start, length: 0))
    }

    override func setAccessibilityFocused(_ focused: Bool) {
        guard focused, let direct, let item = spokenItem else { return }
        if item.rights.focus, direct.send([.int(16), .int(Int(truncatingIfNeeded: item.identity)), .int(0)]) { direct.window?.makeFirstResponder(direct) }
        else if item.rights.reveal, pageRect(clipped: true) == nil,
                let name = direct.session.handle?.observe([.string("elementName"), .int(Int(truncatingIfNeeded: item.identity))]).flatMap({ var name = $0; return name.text() }) {
            _ = direct.reveal(id: name, animated: true, flash: false)
        }
    }

    private func perform(_ index: Int, part: UInt32 = 0, named: Bool = false) -> Bool {
        direct.map { spokenItem?.perform(in: $0.session, index, named: named, part: part) == true } ?? false
    }

    override func accessibilityPerformPress() -> Bool {
        guard let item = spokenItem, item.search else { return perform(0, part: spokenLink?.part ?? 0) }
        guard item.rights.focus, !item.focused, let direct else { return false }
        setAccessibilityFocused(true)
        return direct.editing?.field == item.identity
    }

    override func setAccessibilityValue(_ value: Any?) {
        guard let direct, let item = spokenItem, item.search, info?.enabled == true,
              let text = value as? String ?? (value as? NSAttributedString)?.string else { return }
        let area = direct.bounds
        if direct.session.access(item.page, revision: item.revision, part: 0, command: 14,
                                 arguments: [.int(Int(truncatingIfNeeded: item.identity)), .bool(item.sensitive), .int(5), .null, .string(text),
                                             .double(area.minX), .double(area.minY), .double(area.width), .double(area.height), .double(Date().timeIntervalSince1970)],
                                 reply: { _ = $0.text() }) {
            direct.window?.makeFirstResponder(direct)
            direct.needsLayout = true
        }
    }
    override func accessibilityPerformIncrement() -> Bool { perform(2) }
    override func accessibilityPerformDecrement() -> Bool { perform(3) }

    override func accessibilityPerformShowMenu() -> Bool {
        guard let direct, isAccessibilitySelectorAllowed(#selector(accessibilityPerformShowMenu)), let rect = pageRect(clipped: true) else { return false }
        return direct.openMenu(at: CGPoint(x: rect.midX, y: rect.midY))
    }

    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        guard let direct, spokenLink == nil, let item = spokenItem, !item.commands.isEmpty else { return nil }
        return item.commands.enumerated().map { index, command in
            NSAccessibilityCustomAction(name: direct.session.commandTitle(command)) { [weak direct] in
                direct.map { item.perform(in: $0.session, index, named: true) } == true
            }
        }
    }

    override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool {
        switch selector {
        case #selector(accessibilityPerformIncrement), #selector(accessibilityPerformDecrement): return spokenRights.adjust
        case #selector(setAccessibilityValue(_:)): return spokenItem?.search == true && info?.enabled == true
        case #selector(accessibilityPerformPress): return spokenItem?.search == true ? spokenRights.focus && spokenItem?.focused == false : segment?.press ?? (spokenLink != nil || spokenRights.press != 0)
        case #selector(accessibilityPerformShowMenu): return segment.map { $0.press && $0.menu } ?? (spokenLink == nil && spokenRights.menu)
        case #selector(accessibilityPerformCancel): return false
        default: return super.isAccessibilitySelectorAllowed(selector)
        }
    }
}

extension LoomHostedAccessibilityList {
    var children: [Any] { rows() + NSAccessibility.unignoredChildren(from: supplementaryViews()) }
    var spokenRows: [Any] { rows().compactMap { $0 as? NSAccessibilityRow } }
    func supplementary(at point: NSPoint) -> Any? {
        supplementaryViews().reversed().lazy.filter { !$0.isHiddenOrHasHiddenAncestor && $0.accessibilityFrame().contains(point) }
            .compactMap { $0.accessibilityHitTest(point) as? NSAccessibilityProtocol }.first { $0.isAccessibilityElement() }
    }
}

extension LoomAccessibilityRole {
    private static let nativeRoles: [NSAccessibility.Role] = [
        .button, .checkBox, .radioButton, .checkBox, .staticText, .link, .image, .slider,
        .levelIndicator, .progressIndicator, .group, .row, .menuItem, .tabGroup, .textField, .radioGroup,
        .scrollBar, .textField, .group, .group, .scrollArea, .textArea
    ]
    var native: NSAccessibility.Role { Self.nativeRoles[Int(rawValue)] }
}

extension LoomAccessibilityValue {
    var native: Any {
        switch self {
        case let .text(text): return text
        case let .number(number): return NSNumber(value: number)
        case let .state(isOn): return NSNumber(value: isOn ? 1 : 0)
        }
    }
}

extension LoomBusyHost {
    func announceBusyDone() {
        if window?.attachedSheet != nil { return }
        if let key = NSApp.keyWindow, key !== window { return }
        announceBusy(LoomPlatformView.busyDoneText)
    }
    func announceBusy(_ text: String) {
        if let busyAnnouncer { busyAnnouncer(text); return }
        guard NSWorkspace.shared.isVoiceOverEnabled else { return }
        NSAccessibility.post(element: window ?? NSApp as Any, notification: .announcementRequested, userInfo: [.announcement: text, .priority: NSAccessibilityPriorityLevel.high.rawValue])
    }
}

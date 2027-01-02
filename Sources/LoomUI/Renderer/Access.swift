import CLoomHost
import Foundation
import LoomCore

public struct Access {
    public enum Role: UInt32 {
        case group, button, checkBox, radioButton, text, link, image, slider, progress, meter, field, area, search, secret, radioGroup, row, menuItem, tabGroup, tab, toggle, scrollBar
        init(_ role: LoomAccessibilityRole) {
            switch role {
            case .button: self = .button
            case .checkBox: self = .checkBox
            case .radioButton: self = .radioButton
            case .toggle: self = .toggle
            case .staticText: self = .text
            case .link: self = .link
            case .image: self = .image
            case .slider: self = .slider
            case .levelIndicator: self = .meter
            case .progressIndicator: self = .progress
            case .group, .timePicker, .tokens, .scrollArea: self = .group
            case .row: self = .row
            case .menuItem: self = .menuItem
            case .tabGroup: self = .tabGroup
            case .textField, .codeField: self = .field
            case .scrollBar: self = .scrollBar
            case .radioGroup: self = .radioGroup
            case .textArea: self = .area
            }
        }
    }

    public enum Action: UInt32 { case press, menu, increment, decrement, focus, edit, reveal, named, select }

    struct Allowed: OptionSet {
        let rawValue: UInt32
        static let press = Allowed(rawValue: 1 << 5), menu = Allowed(rawValue: 1 << 6), adjust = Allowed(rawValue: 1 << 7)
        static let focus = Allowed(rawValue: 1 << 9), edit = Allowed(rawValue: 1 << 11), reveal = Allowed(rawValue: 1 << 12), select = Allowed(rawValue: 1 << 13)
    }

    public struct Node {
        let element: Element
        weak var screen: Screen?
        var part: UInt32 = 0
        public var role: Role
        var frame = CGRect.zero
        public var label = "", value = "", help = ""
        public var enabled = true
        var focused = false, busy = false
        var on: Bool?, selected: Bool?
        var range: (value: Double, low: Double, high: Double)?
        var text: FieldSpeech?
        var speaks = false
        var allowed: Allowed = []
        var names: [String] = []
        public var link: String?
        var panel: AnyObject?, owner: AnyObject?
        var hostedID: UInt64?, hostedInstance: UInt64?
        var proxy: (name: String, page: UInt64)?
        weak var proxyModel: AnyObject?
        var marksHost = false
        var act: ((Action, Double, String) -> Void)?
        var jump = 0.0
        var horizontal = false

        var id: UInt64 { hostedID ?? UInt64(UInt(bitPattern: ObjectIdentifier(owner ?? panel ?? element))) }

        mutating func markBusy(_ loading: String) {
            (busy, enabled, allowed, names) = (true, false, [], [])
            guard on == nil, element.isInteractive, !Field.takes(element), range == nil || element.kind == .stepSlider || part == 0 && !value.isEmpty else { return }
            if case let .text(text) = LoomAccessibilityValue.whileBusy(.text(value), loading: loading) { value = text }
        }

        var flags: UInt32 {
            var flags = allowed.rawValue
            if !enabled { flags |= 1 }
            if let on { flags |= on ? 6 : 2 }
            if let selected { flags |= selected ? 24 : 8 }
            if range != nil { flags |= 1 << 8 }
            if focused { flags |= 1 << 10 }
            if speaks { flags |= 1 << 14 }
            if horizontal { flags |= 1 << 16 }
            if role == .secret || Field.secret(element) { flags |= 1 << 15 }
            return flags
        }

        var selectedWord: String? { selected == true ? screen?.spokenWord("Selected") : nil }

        func send(marked: UInt64 = 0) {
            loom_access_node(id | marked, part, LoomAccessNode(x: Float(frame.minX), y: Float(frame.minY), w: Float(frame.width), h: Float(frame.height), role: role.rawValue, flags: flags,
                                                      value: range?.value ?? 0, low: range?.low ?? 0, high: range?.high ?? 0, jump: jump), Self.clean(label), Self.clean(value), Self.clean(help))
            if let selectedWord { loom_access_selected_word(Self.clean(selectedWord)) }
            for name in names { loom_access_action(Self.clean(name)) }
            text?.send()
        }

        private static func clean(_ text: String) -> String {
            text.utf8.contains(0) ? text.replacingOccurrences(of: "\0", with: "") : text
        }
    }

    static let actionPart: UInt32 = 1 << 31
    static let hostRow: UInt64 = 1 << 63

    static func joinHosts(_ nodes: inout [Node]) {
        func belongs(_ node: Node, to screen: Screen) -> Bool { node.screen.map { sequence(first: $0, next: \.parent).contains { $0 === screen } } == true }
        var screens: [Screen] = []
        for case let screen? in nodes.lazy.map(\.screen) where screens.last !== screen { screens.append(screen) }
        for child in screens.reversed() {
            guard let host = child.accessHost().screen, host !== child, nodes.contains(where: { belongs($0, to: host) }) else { continue }
            let own = nodes.filter { belongs($0, to: child) }
            nodes.removeAll { belongs($0, to: child) }
            nodes.insert(contentsOf: own, at: (nodes.lastIndex { belongs($0, to: host) } ?? nodes.count - 1) + 1)
        }
    }

    static func nameByHeadings(_ nodes: inout [Node]) {
        let controls = nodes.indices.filter { ![.text, .link, .group].contains(nodes[$0].role) && nodes[$0].part == 0 }
        let headings = LoomSpokenHeadings.find(for: controls, isText: { nodes[$0].role == .text && nodes[$0].screen === nodes[$0 + 1].screen }, label: { nodes[$0].label }, text: { nodes[$0].label })
        for (index, heading) in headings where !heading.isEmpty { nodes[index].label = "\(heading), \(nodes[index].label)" }
    }
}

extension Screen {
    func describe(at time: Double, screenReader: Bool = loom_access_screen_reader()) -> Double? {
        let window = RenderWindows.current
        guard loom_access_active() else {
            if !screenReader { window.announcements.clear() }
            return nil
        }
        let said = window.announcements.nodes(at: time, on: self)
        let busy = busyNodes(at: time), nodes = accessNodes() + busy.nodes + said.nodes
        described = Dictionary(nodes.map { (Described(id: $0.id, part: $0.part), $0) }, uniquingKeysWith: { first, _ in first })
        for node in nodes { node.send() }
        return [busy.next, said.next].compactMap { $0 }.min().map { max(0, $0 - time) }
    }

    public func perform(_ id: UInt64, part: UInt32, action: UInt32, value: Double, text: String) {
        guard let action = Access.Action(rawValue: action), let node = described[Described(id: id, part: part)], let owner = node.screen else { return }
        if node.panel == nil, action == .focus || action == .edit && node.range == nil || action == .select || action == .press && Field.takes(node.element) {
            guard owner.hasKeyboard() else { return }
            release(except: owner)
        }
        owner.perform(node, action, value: value, text: text)
    }
}

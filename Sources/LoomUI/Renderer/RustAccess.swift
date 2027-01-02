import Foundation
import LoomCore

extension Screen {
    private func isReadable(_ sensitive: Bool) -> Bool { !(isOutsideAccess && !hidesHostedViews || isWithheld(sensitive)) }

    func finishRustPage(at time: Double) {
        answerRustWishes()
        if Self.rustTypist == nil { publish() } else { publishRustField() }
        if parent == nil { GlassHost.scale = scale }
        if mediaPlayed { renderPageMedia { if $0.hostedPage?.hearMedia() == true { redraw(196) } } }
        if hostedPage != nil, parent == nil, let next = describe(at: time) { RenderWindows.current.wake(after: next, reason: 105) }
    }

    func rustNodes(readsSensitive: Bool, in area: CGRect) -> [Access.Node] {
        let protected = isReadSecretly
        guard protected || drawsRustPage || isLed, let owner = hostedPage, let page = owner.handle, !rustHoldsRow, let inside = placement.inverse?.bounds(area) else { return [] }
        if !protected { _ = owner.giveDrafts(of: self) }
        var secrets: [UInt32: String] = [:]
        if !protected, readsSensitive, !type.secrets.isEmpty {
            runtime.root.forEachInSubtree { e in
                let text = type.secret(e.style).trimmingCharacters(in: .whitespacesAndNewlines)
                if !text.isEmpty { for handle in owner.handles([e]) { secrets[UInt32(truncatingIfNeeded: handle.index)] = text } }
            }
        }
        let nonce = UInt64.random(in: .min ... .max)
        let listed: [Value] = secrets.isEmpty ? [] : [.string(String(nonce))] + secrets.keys.map { .int(Int($0)) }
        guard var reader = owner.observe(protected ? [.string("protectedAccess"), .double(inside.minX), .double(inside.minY), .double(inside.width), .double(inside.height)]
                : [.string("accessIn"), .bool(readsSensitive), .double(inside.minX), .double(inside.minY), .double(inside.width), .double(inside.height), .list(listed)]), let revision = reader.integer(8),
              let length = reader.count(), var table = reader.slice(length), table.integer(5) == 0x063149504c, let rows = table.values(), table.isAtEnd else { return [] }
        var nodes: [Access.Node] = []
        let policy = !protected && hostingView?.trust == .app ? hostingView?.accessibilityRowProxyPolicy?() : nil
        let proxy = policy.flatMap { hostingView?.element(id: $0.id) }.flatMap { owner.handles([$0]).first }
        for case let .list(row) in rows {
            if row.count == 6 {
                guard let name = row[0].asString else { continue }
                let frame = CGRect(x: row[2].asDouble ?? 0, y: row[3].asDouble ?? 0, width: row[4].asDouble ?? 0, height: row[5].asDouble ?? 0)
                nodes += slotNodes(name, readsSensitive: readsSensitive, in: placement.bounds(frame), waits: row[1].isTruthy)
            } else if var node = rustNode(row, owner, page, revision, readsSensitive, inside, &reader) {
                if let proxy, let policy, node.hostedInstance == UInt64(truncatingIfNeeded: proxy.id) {
                    guard !hostLeavesOut(proxy.element) else { continue }
                    if policy.includes, let model = policy.model { (node.proxy, node.proxyModel) = ((policy.id, page), model) }
                }
                if node.hostedInstance.flatMap({ hostingView?.hostsControl($0) }) != true { nodes.append(node) }
            } else { return [] }
        }
        guard reader.isAtEnd else { return [] }
        guard !secrets.isEmpty else { return nodes }
        for i in nodes.indices {
            (nodes[i].label, nodes[i].value, nodes[i].help) = (LoomSpokenContent.recite(nodes[i].label, nonce, secrets), LoomSpokenContent.recite(nodes[i].value, nonce, secrets), LoomSpokenContent.recite(nodes[i].help, nonce, secrets))
        }
        Access.nameByHeadings(&nodes)
        return nodes
    }

    func slotNodes(_ name: String, readsSensitive: Bool, in area: CGRect, waits: Bool) -> [Access.Node] {
        guard let child = nested[name], child.parent === self, child.isReadable(readsSensitive), let element = child.hostElement, !hostLeavesOut(element) else { return [] }
        var inner = child.accessNodes(readsSensitive: readsSensitive, in: area, isEmbedded: true)
        if waits { for i in inner.indices where !inner[i].busy { inner[i].markBusy(spokenWord("Loading")) } }
        return inner
    }

    private func rustNode(_ row: [Value], _ owner: RustHostedPage, _ page: UInt64, _ revision: UInt64, _ sensitive: Bool, _ area: CGRect, _ speech: inout LoomRustReader) -> Access.Node? {
        let whole = row.map { UInt64(bitPattern: Int64($0.asInt ?? 0)) }, numbers = row.map { $0.asDouble ?? 0 }, texts = row.map { $0.asString ?? "" }, flags = row.map { if case let .bool(on) = $0 { on } else { Bool?.none } }
        guard (16...18).contains(row.count), let role = Access.Role(rawValue: UInt32(whole[2])), let range = row[11].asList?.compactMap(\.asDouble), let offers = row[15].asList else { return nil }
        let element = !isReadSecretly && document.uses(.panel3d) ? runtime.projectedElement(instance: whole[0]) : nil
        var node = Access.Node(element: element ?? runtime.root, screen: self, part: UInt32(whole[1]), role: role, frame: placement.bounds(CGRect(x: numbers[7], y: numbers[8], width: numbers[9], height: numbers[10])),
                               label: texts[12], value: texts[13], help: texts[14], enabled: flags[4] == true, on: flags[5], selected: flags[6], range: range.count == 3 ? (range[0], range[1], range[2]) : nil,
                               allowed: .init(rawValue: UInt32(whole[3] & 0x1ffff)), names: offers.compactMap { ($0.asList?.last ?? $0).asString }, link: row.count == 17 ? row[16].asString : nil, owner: owner, hostedID: 1 << 61 | (page & 0xffff) << 40 | whole[0], hostedInstance: whole[0])
        node.focused = row.count == 17 && flags[16] == true
        if whole[3] & 1 << 17 != 0 {
            guard let runs = LoomFieldTextRuns(reading: &speech), let focused = speech.byte() else { return nil }
            node.text = FieldSpeech(runs: runs)
            if focused == 1 {
                guard let a = speech.count(), let b = speech.count(), let c = speech.count(), let d = speech.count(), let count = speech.count(), count <= runs.runs.count else { return nil }
                node.text?.selection = (.init(run: a, character: b), .init(run: c, character: d))
                for _ in 0..<count {
                    if speech.byte() == 0 { node.text?.boxes.append(nil); continue }
                    guard let rect = speech.rect(), let characters = speech.items(minimum: 16, { $0.size() }) else { return nil }
                    node.text?.boxes.append(.init(frame: placement.bounds(rect), characters: characters.map { (Double($0.width), Double($0.height)) }))
                }
            }
        }
        if row.count == 18 { (node.jump, node.horizontal) = (numbers[16], flags[17] == true) }
        let chip = role == .button && node.selected != nil
        node.act = { [weak self, weak root = frameRoot, identity = whole[0], part = node.part, input = node.allowed.contains(.focus)] action, value, text in
            guard let self, !isReadSecretly, hostedPage === owner, owner.handle == page, isLed ? sequence(first: self, next: \.parent).allSatisfy({ view in view.parent?.nested.values.contains(where: { $0 === view }) != false }) : root.map(self.isDrawn(with:)) == true, isReadable(sensitive), !isBusy(runtime.root) else { return }
            let given = action == .named ? Value.list(offers) : .string(value.isFinite && input && action == .edit ? String(value) : text)
            let args: [Value] = [.int(Int(truncatingIfNeeded: identity)), .bool(sensitive), .int(Int(action.rawValue)), value.isFinite ? .double(value) : .null, given,
                                 .double(area.minX), .double(area.minY), .double(area.width), .double(area.height), .double(owner.now)]
            var link: String?
            guard runtime.pageSession?.access(page, revision: revision, part: part, command: 14, arguments: args, reply: { link = $0.text() }) == true else { return }
            _ = owner.readMotion(turnedAt: owner.now)
            if let link, !link.isEmpty { open(link: link) }
            if input || chip && action == .press {
                if !isRustTyping && chip { blurAll() }
                takeRustKeys(except: self)
                typing.page = self
            }
            publishRustField()
            if action == .focus, let field = rustFieldElement, field.kind == .textField, !field.style.secretField.isEmpty {
                leaveRust()
                _ = focus(field, selectAll: false)
            }
            redraw(197)
        }
        return node
    }
}

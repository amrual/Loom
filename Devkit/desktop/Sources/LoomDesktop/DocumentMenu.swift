#if LOOM_PORTABLE
import CLoomHost
import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomRenderer
import LoomUI

final class DocumentMenu {
    struct Row {
        let title: String
        let isEnabled, isHeader, isChecked: Bool
    }

    private static let chrome = Result { try LoomCompiler.compile(source) }
    private static let source = #"""
    meta background = "clear"
    state items = []
    state selected = -1
    state hovered = -1
    state scrolls = false
    state least = 0
    state room = 400

    component Entry(row, i) {
        HStack(spacing: 0) {
            Text(row.title).font(size: 13).color(row.quiet ? "secondary" : "text").lineLimit(row.lines).frame(maxWidth: room)
            Spacer()
            if row.checked {
                Path("M0 4.5L3 8L9 0.5").border(.accent, width: 1.5).lineCap("round").frame(width: 9, height: 8.5).opacity(row.enabled ? 1 : 0.4).margin(leading: 14)
            }
        }.padding(h: 9, v: 4).frame(minHeight: 26).fillWidth().background(!row.quiet && (i == selected || i == hovered) ? "text@0.1" : "clear").cornerRadius(7).margin(h: 5, v: 1)
    }
    component Rows() {
        VStack(spacing: 0) {
            for row, i in items key i {
                if row.heading {
                    Entry(row: row, i: i).id("menu.\(i)")
                } else {
                    Entry(row: row, i: i).disabled(!row.enabled).pressOpacity(1).onTap { emit("menuPick", i) }
                        .accessibility(row.name, role: "menuItem", selected: row.checked ? true : nil).id("menu.\(i)")
                }
            }
        }.padding(v: 5).frame(minWidth: least).fillWidth()
    }

    if scrolls { ScrollView { Rows() }.id("menu.list") } else { Rows() }
    """#

    let presenter: LoomMenuPresenter
    private weak var opener: LoomView?
    private weak var level: LoomView?
    private let rows: [LoomMenuEntry]
    private var picked: ((Int?) -> Void)?
    var isShown: Bool { !presenter.isClosed }

    private init(_ options: [Row], from opener: LoomView?, in host: HostWindow, least: CGFloat, picked: @escaping (Int?) -> Void) throws {
        let chrome = try Self.chrome.get(), theme = opener?.theme ?? .light
        (self.opener, self.picked) = (opener, picked)
        rows = options.enumerated().map { index, option in
            let name = option.title, enabled = option.isEnabled && !option.isHeader
            let shown = !option.isHeader && name.count > 30 ? String(name.prefix(27)) + "..." : name
            let data: [String: Value] = ["title": .string(shown), "name": .string(name), "heading": .bool(option.isHeader), "enabled": .bool(option.isEnabled),
                                         "quiet": .bool(!enabled), "checked": .bool(option.isChecked), "lines": .int(name.contains("\n") ? 2 : 1)]
            var entry = LoomMenuEntry(title: name, enabled: enabled, data: .record(LoomRecord(data)))
            (entry.id, entry.inert) = (.int(index), option.isHeader)
            return entry
        }
        let state: [String: Value] = ["room": .double(Double(max(60, (host.stage?.window.root.bounds.width ?? 0) - 150))), "least": .double(Double(least))]
        presenter = LoomMenuPresenter(entries: rows, style: Self.style(theme)) { Self.list(chrome, theme, state.merging(["items": $0]) { $1 }) }
        presenter.blocksParentInput = true
        presenter.onLevel = { [weak self] view, _ in self?.level = view }
        presenter.onPick = { [weak self] _ in self?.finish(self?.presenter.pickedRow?.entry.id.asInt) }
        presenter.onClose = { [weak self, weak host] in
            guard let self else { return }
            if host?.menu === self { host?.menu = nil }
            finish(nil)
        }
    }

    private static func style(_ theme: LoomTheme) -> LoomMenuPresenter.Style {
        let fill = theme.isDark ? theme.color(ColorRef.withAlpha(.token("card"), 0.35), default: "card") : LoomTheme.rgb(0xffffff, 0.45)
        return LoomMenuPresenter.Style(backdrop: .blur, dark: theme.isDark, fill: fill, consumeOutsideClick: true, keyboardSubmenus: true)
    }

    private static func list(_ chrome: Document, _ theme: LoomTheme, _ state: [String: Value]) -> LoomView {
        let view = LoomView(document: chrome, theme: theme, initialState: state, trust: .app, startsSources: false)
        view.acceptsFocus = false
        return view
    }

    func followTheme() {
        guard let theme = opener?.theme, theme.isDark != presenter.style.dark else { return }
        presenter.wear(Self.style(theme))
        level?.theme = theme
    }

    private func finish(_ row: Int?) {
        let picked = picked
        self.picked = nil
        picked?(row)
    }

    func close() { presenter.close() }

    @discardableResult
    static func show(_ options: [Row], from opener: LoomView?, over view: LoomHostView, in host: HostWindow, covering covered: CGRect, picked: @escaping (Int?) -> Void) -> DocumentMenu? {
        guard let stage = host.stage else { return nil }
        let menu: DocumentMenu
        do { menu = try DocumentMenu(options, from: opener, in: host, least: covered.width, picked: picked) } catch {
            Log.warn("\(error)")
            return nil
        }
        guard !menu.rows.isEmpty else { return nil }
        host.menu?.close()
        let event = stage.pointerEvent(at: menu.trigger(covering: covered), like: (view as? LoomView)?.pressTapEvent)
        stage.screen.makeWay()
        host.menu = menu
        menu.presenter.show(event: event, from: view)
        loom_host_redraw(36)
        return menu
    }

    private func trigger(covering covered: CGRect) -> CGPoint {
        if covered.size == .zero { return covered.origin }
        presenter.staysAtTrigger = true
        let row = rows.firstIndex { $0.data.fields?["checked"]?.isTruthy == true } ?? 0
        let view = try? Self.list(Self.chrome.get(), opener?.theme ?? .light, ["items": .list(rows.map(\.data)), "least": .double(Double(covered.width))])
        if rows[row].selectable, rows[row].enabled { presenter.firstRow = row }
        _ = view.map { LoomMenuLayout.naturalSize($0) }
        let middle = view.flatMap { view in view.element(id: "menu.\(row)").map { view.rect(of: $0).midY } } ?? 0
        return CGPoint(x: LoomView.interfaceRightToLeft ? covered.maxX + 2 : covered.minX - 2, y: covered.midY - middle)
    }
}

extension LoomView {
    static func hosting(_ screen: Screen) -> LoomView {
        screen.keepsTheme = true
        let usual = makeSurface
        makeSurface = { _ in screen }
        defer { makeSurface = usual }
        let view = LoomView(document: screen.document, context: LoomUIContext(theme: .light, localize: { [weak screen] in screen?.localized($0) ?? $0 }),
                            trust: screen.runtime.trust, startsSources: false, rendersInitially: false, layoutDirection: screen.rightToLeft ? .rightToLeft : .leftToRight)
        view.backgroundToken = "clear"
        return view
    }
}
#endif

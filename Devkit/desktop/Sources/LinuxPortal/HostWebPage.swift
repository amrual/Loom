import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public struct HostWebOption {
    public let title: String
    public let command: String?
    public let isEnabled, isHeader, isChecked: Bool

    init(_ values: [String: Any]) {
        (title, command) = (values["title"] as? String ?? "", values["command"] as? String)
        isEnabled = values["enabled"] as? Bool ?? true
        isHeader = values["header"] as? Bool ?? false
        isChecked = values["checked"] as? Bool ?? false
    }

    init(_ option: LoomWebkitOption) {
        (title, command) = (String(cString: option.title), option.command.map { String(cString: $0) })
        (isEnabled, isHeader, isChecked) = (option.enabled, option.header, option.checked)
    }
}

public struct HostWebField: Equatable {
    public let caret: CGRect
    public let fontSize: Double
    public let ink: [Double]
    public let paper: [Double]
    public let isSecret: Bool

    init(_ event: LoomWebkitEvent) {
        func parts(_ color: LoomWebkitColor) -> [Double] { [color.red, color.green, color.blue, color.alpha] }
        caret = CGRect(event.area)
        (fontSize, ink, paper, isSecret) = (event.field.size, parts(event.field.ink), parts(event.field.paper), event.field.secret)
    }
}

private extension CGRect {
    init(_ area: LoomWebkitArea) { self.init(x: area.x, y: area.y, width: area.width, height: area.height) }
}

public protocol HostWebPane: PlatformHost {
    var page: HostWebPage? { get set }
    var pasteTitle: String { get }
    var isDark: Bool { get }
    func offer(_ options: [HostWebOption], over area: CGRect?, chosen: @escaping (Int?) -> Void)
    func withdrawOptions()
    func pageOffersKey(_ name: String, modifiers: UInt32) -> Bool
}

private final class HostWebHistoryItem: PlatformWebHistoryItem {
    let number: Int
    init(_ number: Int) { self.number = number }
}

public final class HostWebPage: LinuxWebPage {
    public private(set) var picture: UInt32?
    public private(set) var cursor: UInt32 = 0
    public private(set) var field: HostWebField?
    public private(set) var composed = ""
    private(set) var id: UInt32 = 0
    let pane: HostWebPane?
    private weak var client: LinuxWebPageClient?
    private var items: (back: [HostWebHistoryItem], forward: [HostWebHistoryItem]) = ([], [])
    private var answers: [UInt32: (Result<Any?, PlatformWebScriptError>) -> Void] = [:]
    private var lastCall: UInt32 = 0
    private let scrolls: Bool
    private var place: (width: Int, height: Int, scale: Double, isDark: Bool)?
    private var scale = 1.0
    private var fillsScreen = false
    private lazy var keys = HostPageKeys { [weak self] in self?.pane?.pageOffersKey($0, modifiers: $1) ?? false }

    init(_ options: [String: Any], scrolls: Bool = true, pane: HostWebPane?, client: LinuxWebPageClient) {
        (self.scrolls, self.pane, self.client) = (scrolls, pane, client)
        id = HostWebEngine.shared.open(self, options)
        pane?.page = self
    }

    private var ownsPane: Bool { pane == nil || pane?.page === self }

    @discardableResult
    func send(_ action: String, ticket: UInt32 = 0, _ values: [String: Any] = [:]) -> Bool { id != 0 && HostWebEngine.shared.send(action, page: id, ticket: ticket, values) }

    public func show(in _: UInt32, area: CGRect, clip _: CGRect, under _: [CGRect] = [], isReachable _: Bool = true) {
        guard let pane, case let width = pane.bounds.width, width > 0 else { return }
        let next = (width: Int(area.width.rounded()), height: Int(area.height.rounded()), scale: Double(area.width / width), isDark: pane.isDark)
        guard place.map({ $0 != next }) ?? true, next.width > 0, next.height > 0 else { return }
        guard send("size", ["width": next.width, "height": next.height, "scale": next.scale, "dark": next.isDark]) else { return }
        place = next
        scale = next.scale
    }

    public func hide() {
        guard place != nil else { return }
        place = nil
        send("hide")
    }

    public func sizeChanged() { client?.receive(.resized) }
    public func windowChanged() { client?.receive(.window(pane?.hostWindow)) }

    func receive(_ event: LoomWebkitEvent) {
        let text = event.text.map { String(cString: $0) }, detail = event.detail.map { String(cString: $0) }
        switch event.kind {
        case .cursor: cursor = event.code
        case .fieldChanged:
            field = event.flag ? HostWebField(event) : nil
            if field == nil { composed = "" }
            loom_host_redraw(31)
        case .offered, .paste: offer(event)
        case .copied: if let text, LinuxPlatform.copyThroughPasteboard()?(text) != true { loom_host_copy(text) }
        case .answer: answer(event.ticket, text, error: detail)
        case .fullScreen: fillsScreen = event.flag
        case .picture: picture = event.code
        case .key: key(detail ?? "", text: text ?? "", flags: event.code)
        case .ended: end()
        case .abandoned: close()
        case .message:
            let body = text.flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8), options: .fragmentsAllowed) }
            if !keys.hears(body as? String ?? ""), ownsPane { client?.receive(.message(body: body, isMainFrame: event.flag, origin: detail)) }
        default:
            if event.kind == .historyChanged { change(event.history) }
            if ownsPane { self.event(event, text ?? "").map { client?.receive($0) } } else if event.ticket != 0 { reply(event.ticket, false) }
        }
    }

    private func offer(_ event: LoomWebkitEvent) {
        let ticket = event.ticket, asksToPaste = event.kind == .paste
        guard let pane, pane.page === self else { return choose(ticket, nil, pastes: false) }
        let options = asksToPaste ? [HostWebOption(["title": pane.pasteTitle])] : (0 ..< event.options.length).map { HostWebOption(loom_webkit_option(event.options, $0)) }
        let area = event.area, over = event.flag ? CGRect(x: area.x / scale, y: area.y / scale, width: area.width / scale, height: area.height / scale) : nil
        pane.withdrawOptions()
        guard !options.isEmpty else { return }
        guard pane.page === self else { return choose(ticket, nil, pastes: false) }
        var waits = true
        pane.offer(options, over: over) { [weak self] index in
            guard waits else { return }
            waits = false
            let index = self?.pane?.page === self ? index : nil
            self?.choose(ticket, index, pastes: index.map { options.indices.contains($0) && (asksToPaste || options[$0].command == "paste") } ?? false)
        }
    }

    private func choose(_ ticket: UInt32, _ index: Int?, pastes: Bool) {
        send("answer", ticket: ticket, index.map { ["index": $0, "text": pastes ? Platform.current.pasteboard.string(forType: .string) ?? "" : ""] } ?? [:])
    }

    private func reply(_ ticket: UInt32, _ value: Any) { send("answer", ticket: ticket, ["value": value]) }

    private func withdrawOptions() { if pane?.page === self { pane?.withdrawOptions() } }

    public func compose(_ text: String) {
        composed = text
        loom_host_redraw(31)
    }

    public func commit(_ text: String, as action: String = "commit") {
        compose("")
        if !text.isEmpty { send(action, ["text": text]) }
    }

    public func mouse(_ kind: UInt32, at point: CGPoint, button: UInt32, clicks: UInt32, modifiers: UInt32) {
        let kinds: [LoomWebkitInputKind] = [.move, .press, .release]
        guard let kind = kinds.indices.contains(Int(kind)) ? kinds[Int(kind)] : nil else { return }
        _ = loom_webkit_input(id, LoomWebkitInput(kind: kind, x: point.x * scale, y: point.y * scale, dx: 0, dy: 0, button: button, clicks: clicks, modifiers: modifiers))
    }

    public func scroll(at point: CGPoint, dx: Double, dy: Double, modifiers: UInt32) -> Bool {
        guard scrolls || dx != 0 else { return false }
        return loom_webkit_input(id, LoomWebkitInput(kind: .wheel, x: point.x * scale, y: point.y * scale, dx: dx * scale, dy: dy * scale, button: 0, clicks: 0, modifiers: modifiers))
    }

    public func focus(step: Int32 = 0) { loom_webkit_focus(id, true, step) }

    public func unfocus() {
        loom_webkit_focus(id, false, 0)
        composed = ""
    }

    func key(_ name: String, text: String, flags: UInt32) {
        let isDown = flags & 16 != 0, command: UInt32 = flags & 2 != 0 ? 16 : 0
        if isDown, !fillsScreen, composed.isEmpty, keys.takes(name, modifiers: flags & ~16 | command) { return }
        if isDown, text.isEmpty, name.count == 1, flags & 14 == 0 { return }
        if isDown, !text.isEmpty, !composed.isEmpty { compose("") }
        if flags & 15 == 2, ["c", "v", "x"].contains(name) {
            guard isDown else { return }
            if name != "v" { send("copy", ["cuts": name == "x"]) } else if !text.isEmpty { send("insert", ["text": text]) }
            return
        }
        send("key", ["key": name, "text": text, "modifiers": Int(flags & 15), "down": isDown])
    }

    private func end() {
        (field, composed, fillsScreen) = (nil, "", false)
        withdrawOptions()
        failAnswers()
        client?.receive(.crashed)
    }

    public func close() {
        let closing = id
        id = 0
        client = nil
        withdrawOptions()
        if closing != 0 { HostWebEngine.shared.close(closing) }
        if pane?.page === self {
            pane?.page = nil
            pane?.removeFromSuperview()
        }
        picture = nil
        failAnswers()
    }

    public var host: PlatformHost? { pane }
    public var history: (back: [PlatformWebHistoryItem], forward: [PlatformWebHistoryItem]) { (items.back, items.forward) }

    public func load(_ url: URL, prefersCache: Bool) { load(PlatformWebRequest(url, prefersCache: prefersCache)) }

    private func navigate(_ action: String, _ values: [String: Any] = [:]) {
        if field != nil || !composed.isEmpty {
            field = nil
            compose("")
        }
        withdrawOptions()
        send(action, values)
    }

    public func load(_ request: PlatformWebRequest) {
        navigate("load", ["url": request.url.absoluteString, "cached": request.prefersCache, "referrer": request.referrer ?? ""])
    }

    public func reload() { navigate("reload") }
    public func stop() { send("stop") }
    public func go(to item: PlatformWebHistoryItem) { if let item = item as? HostWebHistoryItem { navigate("go", ["item": item.number]) } }
    public func run(_ script: String, completion: @escaping (Any?) -> Void) { ask("run", ["script": script]) { completion((try? $0.get()) ?? nil) } }

    public func call(_ function: String, arguments: [String: Any], isolated: Bool, completion: @escaping (Result<Any?, PlatformWebScriptError>) -> Void) {
        ask("call", ["function": function, "arguments": arguments, "isolated": isolated], completion)
    }

    public func find(_ text: String, backwards: Bool, completion: @escaping (Bool) -> Void) {
        ask("find", ["text": text, "backwards": backwards]) { completion(((try? $0.get()) ?? nil) as? Bool ?? false) }
    }

    public func setBackground(_ color: PlatformColor) {
        let parts = color.components.map(Double.init)
        send("background", ["color": parts.count < 4 ? Array(repeating: parts.first ?? 0, count: 3) + [parts.last ?? 1] : Array(parts.prefix(4))])
    }

    private func ask(_ action: String, _ values: [String: Any], _ answer: @escaping (Result<Any?, PlatformWebScriptError>) -> Void) {
        lastCall += 1
        let call = lastCall
        answers[call] = answer
        if !send(action, ticket: call, values) { self.answer(call, nil, error: "The page didn't answer.") }
    }

    private func answer(_ call: UInt32, _ value: String?, error: String?) {
        guard let answer = answers.removeValue(forKey: call) else { return }
        if let error { return answer(.failure(PlatformWebScriptError(error))) }
        answer(.success(value.flatMap { try? JSONSerialization.jsonObject(with: Data($0.utf8), options: .fragmentsAllowed) }))
    }

    private func failAnswers() {
        let waiting = answers.values
        answers = [:]
        for answer in waiting { answer(.failure(PlatformWebScriptError("The page didn't answer."))) }
    }

    private func change(_ history: LoomWebkitHistory) {
        let known = Dictionary((items.back + items.forward).map { ($0.number, $0) }, uniquingKeysWith: { first, _ in first })
        let items = (0 ..< history.back + history.forward).map { Int(loom_webkit_item(history, $0)) }.map { known[$0] ?? HostWebHistoryItem($0) }
        self.items = (Array(items.prefix(history.back)), Array(items.dropFirst(history.back)))
    }

    private func event(_ event: LoomWebkitEvent, _ text: String) -> LinuxWebEvent? {
        let answer: (Any) -> Void = { [weak self, ticket = event.ticket] in self?.reply(ticket, $0) }
        switch event.kind {
        case .started: return .load(.started)
        case .redirected: return .load(.redirected)
        case .committed: return .load(.committed)
        case .finished: return .load(.finished)
        case .address: return .address(text)
        case .decide: return .navigation(LinuxWebNavigation(url: text, isLink: event.flag, isNewWindow: event.code != 0), answer)
        case .failed:
            let reasons: [PlatformWebLoadError] = [.other, .cancelled, .interrupted, .hostNotFound, .fileNotFound]
            return .failed(reasons[Int(event.code)])
        case .title: return .title(text)
        case .progress: return .progress(event.value)
        case .historyChanged: return .history
        case .window: return .newWindow(text)
        case .closed: return .closed
        case .alert: return .alert(text) { answer(true) }
        case .confirm: return .confirm(text, answer)
        case .files: return .chooseFiles(multiple: event.flag) { answer($0?.map(\.absoluteString) ?? []) }
        case .capture: return .capture(PlatformWebCapture(rawValue: Int(event.code)) ?? .cameraAndMicrophone, answer)
        case .resource:
            return .resource(text) { response in
                answer(response.map { ["status": $0.status, "headers": $0.headers, "body": $0.body.base64EncodedString()] as [String: Any] } ?? [:])
            }
        default: return nil
        }
    }
}

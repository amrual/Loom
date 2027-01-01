import CLoomHost
import Foundation
import HostInput
import PlatformServices

public struct HostWebOption {
    public let title: String
    public let command, key: String?
    public let isEnabled, isHeader, isChecked: Bool

    init(_ option: LoomWebkitOption) {
        (title, command, key) = (String(cString: option.title), option.command.map { String(cString: $0) }, option.key.map { String(cString: $0) })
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
    var isDark: Bool { get }
    func offer(_ options: [HostWebOption], over area: CGRect?, chosen: @escaping (Int?) -> Void)
    func withdrawOptions()
    func pageOffersKey(_ name: String, modifiers: UInt32) -> Bool
}

public final class HostWebPage: PlatformWebView {
    public private(set) var picture: UInt32?
    public private(set) var cursor: UInt32 = 0
    public private(set) var field: HostWebField?
    public private(set) var composed = ""
    private(set) var id: UInt32 = 0
    public private(set) var url: URL?
    private(set) var pane: HostWebPane?
    private var handler: ((PlatformWebEvent) -> Void)?
    private var items: (back: [HostWebHistoryItem], forward: [HostWebHistoryItem]) = ([], [])
    private var answers: [UInt32: (Result<Any?, PlatformWebScriptError>) -> Void] = [:]
    private let loads = HostWebLoads()
    private let loaders: HostWebLoaders
    private var lastCall: UInt32 = 0

    init(_ options: [String: Any]?, loaders: [String: PlatformWebViewSetup.Loader] = [:], pane: HostWebPane?, _ handler: @escaping (PlatformWebEvent) -> Void) {
        self.loaders = HostWebLoaders(loaders)
        (self.pane, self.handler) = (pane, handler)
        id = options.map { HostWebEngine.shared.open(self, $0) } ?? 0
        pane?.page = self
    }

    func leavePane() {
        pane?.page = nil
        pane?.removeFromSuperview()
        pane = nil
    }

    deinit { close(ownsPane: pane?.page == nil) }

    private var ownsPane: Bool { pane == nil || pane?.page === self }

    @discardableResult
    func send(_ action: String, ticket: UInt32 = 0, _ values: [String: Any] = [:]) -> Bool { id != 0 && HostWebEngine.shared.send(action, page: id, ticket: ticket, values) }

    public func show(in _: UInt32, area: CGRect, clip _: CGRect, under _: [CGRect] = [], isReachable _: Bool = true) {
        guard let pane else { return }
        show(area.size, across: pane.bounds.width, isDark: pane.isDark)
    }

    func show(_ size: CGSize, across width: CGFloat, isDark: Bool = false) {
        _ = loom_webkit_input(id, LoomWebkitInput(kind: .show, x: size.width, y: size.height, dx: width, dy: 0, button: 0, clicks: 0, modifiers: isDark ? 1 : 0))
    }

    public func hide() { _ = loom_webkit_input(id, LoomWebkitInput(kind: .hide, x: 0, y: 0, dx: 0, dy: 0, button: 0, clicks: 0, modifiers: 0)) }

    public func sizeChanged() { handler?(.resized) }
    public func windowChanged() { handler?(.window(pane?.hostWindow)) }

    func receive(_ event: LoomWebkitEvent) -> Bool {
        let text = event.text.map { String(cString: $0) }, detail = event.detail.map { String(cString: $0) }
        switch event.kind {
        case .cursor: cursor = event.code
        case .fieldChanged: (field, composed) = (event.flag ? HostWebField(event) : nil, text ?? "")
        case .offered, .paste: offer(event)
        case .copied: if let text, LinuxPlatform.copyThroughPasteboard()?(text) != true { loom_host_copy(text) }
        case .answer: answer(event.ticket, text, error: detail)
        case .picture: picture = event.code
        case .key: return pane?.pageOffersKey(detail ?? "", modifiers: event.code) ?? false
        case .ended: end()
        case .abandoned: close()
        default:
            if event.kind == .historyChanged { change(event.history) }
            if ownsPane { tell(event, text, detail) } else if event.ticket != 0 { reply(event.ticket, false) }
        }
        return true
    }

    private func offer(_ event: LoomWebkitEvent) {
        let ticket = event.ticket
        guard let pane, pane.page === self else { return choose(ticket, nil, pastes: false) }
        let options = (0 ..< event.options.length).map { HostWebOption(loom_webkit_option(event.options, $0)) }, over = event.flag ? CGRect(event.area) : nil
        pane.withdrawOptions()
        guard !options.isEmpty else { return }
        guard pane.page === self else { return choose(ticket, nil, pastes: false) }
        var waits = true
        pane.offer(options, over: over) { [weak self] index in
            guard waits else { return }
            waits = false
            let index = self?.pane?.page === self ? index : nil
            self?.choose(ticket, index, pastes: index.map { options.indices.contains($0) && options[$0].command == "paste" } ?? false)
        }
    }

    private func choose(_ ticket: UInt32, _ index: Int?, pastes: Bool) {
        send("answer", ticket: ticket, index.map { ["index": $0, "text": pastes ? Platform.current.pasteboard.string(forType: .string) ?? "" : ""] } ?? [:])
    }

    private func reply(_ ticket: UInt32, _ value: Any) { send("answer", ticket: ticket, ["value": value]) }

    private func withdrawOptions() { if pane?.page === self { pane?.withdrawOptions() } }

    public func compose(_ text: String) { send("compose", ["text": text]) }
    public func commit(_ text: String, as action: String = "commit") { send(action, ["text": text]) }

    public func mouse(_ kind: UInt32, at point: CGPoint, button: UInt32, clicks: UInt32, modifiers: UInt32) {
        let kinds: [LoomWebkitInputKind] = [.move, .press, .release]
        guard let kind = kinds.indices.contains(Int(kind)) ? kinds[Int(kind)] : nil else { return }
        _ = loom_webkit_input(id, LoomWebkitInput(kind: kind, x: point.x, y: point.y, dx: 0, dy: 0, button: button, clicks: clicks, modifiers: modifiers))
    }

    public func scroll(at point: CGPoint, dx: Double, dy: Double, modifiers: UInt32) -> Bool {
        loom_webkit_input(id, LoomWebkitInput(kind: .wheel, x: point.x, y: point.y, dx: dx, dy: dy, button: 0, clicks: 0, modifiers: modifiers))
    }

    public func focus(step: Int32 = 0) { loom_webkit_focus(id, true, step) }

    public func unfocus() { loom_webkit_focus(id, false, 0) }

    private func end() {
        (field, composed) = (nil, "")
        withdrawOptions()
        failAnswers()
    }

    public func close() { close(ownsPane: pane?.page === self) }

    private func close(ownsPane: Bool) {
        guard handler != nil else { return }
        (handler, url) = (nil, nil)
        let closing = id
        id = 0
        if ownsPane { pane?.withdrawOptions() }
        if closing != 0 { HostWebEngine.shared.close(closing) }
        loaders.cancel()
        if ownsPane { leavePane() }
        (picture, items, pane) = (nil, ([], []), nil)
        failAnswers()
    }

    public var host: PlatformHost? { pane }
    public var canFind: Bool { id != 0 }
    public var history: (back: [PlatformWebHistoryItem], forward: [PlatformWebHistoryItem]) { (items.back, items.forward) }

    public func load(_ request: PlatformWebRequest) -> PlatformWebLoad? {
        guard handler != nil else { return nil }
        let (number, load) = loads.start()
        if id == 0 {
            HostMainQueue.async { [weak self] in self?.handler?(.failed(.other, isCommitted: false)) }
        } else {
            send("load", ticket: number, ["url": request.url.absoluteString, "cached": request.prefersCache, "referrer": request.referrer ?? ""])
        }
        return load
    }

    public func loadFile(_ url: URL) { _ = load(PlatformWebRequest(url)) }
    public func reload() { send("reload") }
    public func stopLoading() { send("stop") }
    public func goBack() { items.back.last.map(go) }
    public func goForward() { items.forward.first.map(go) }
    public func go(to item: PlatformWebHistoryItem) { if let item = (items.back + items.forward).first(where: { $0 === item }) { send("go", ["item": item.number]) } }
    public func run(_ script: String, completion: ((Any?) -> Void)?) { ask("run", ["script": script]) { completion?((try? $0.get()) ?? nil) } }

    public func call(_ function: String, arguments: [String: Any], isolated: Bool, completion: @escaping (Result<Any?, PlatformWebScriptError>) -> Void) {
        guard id != 0 else { return completion(.failure(PlatformWebScriptError("The page is closed."))) }
        guard JSONSerialization.isValidJSONObject(arguments) else { return completion(.failure(PlatformWebScriptError("The arguments can't be sent to the page."))) }
        ask("call", ["function": function, "arguments": arguments, "isolated": isolated], completion)
    }

    public func find(_ text: String, backwards: Bool, completion: @escaping (Bool) -> Void) {
        guard !text.isEmpty else { return completion(false) }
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
        answer(.success(value.flatMap(HostWebText.value)))
    }

    private func failAnswers() {
        let waiting = answers.values
        answers = [:]
        for answer in waiting { answer(.failure(PlatformWebScriptError("The page didn't answer."))) }
    }

    private func change(_ history: LoomWebkitHistory) {
        let items = HostWebHistoryItem.items((0 ..< history.back + history.forward).map { Int(loom_webkit_item(history, $0)) }, known: items.back + items.forward)
        self.items = (Array(items.prefix(history.back)), Array(items.dropFirst(history.back)))
    }

    private func tell(_ event: LoomWebkitEvent, _ said: String?, _ detail: String?) {
        let text = said ?? "", answer: (Any) -> Void = { [weak self, ticket = event.ticket] in self?.reply(ticket, $0) }
        switch event.kind {
        case .started: handler?(.started)
        case .redirected: handler?(.redirected(loads.load(event.code)))
        case .committed:
            handler?(.committed(loads.load(event.code)))
            handler?(.resized)
        case .finished: handler?(.finished)
        case .address:
            url = URL(string: text)
            if let url { handler?(.address(url)) }
        case .decide:
            let request = PlatformWebNavigationRequest(url: URL(string: text), isLink: event.flag, isFromMainFrame: true, target: event.code != 0 ? .newWindow : .mainFrame)
            handler?(.decide(request, PlatformReply(fallback: false, answer)))
        case .failed:
            let reasons: [PlatformWebLoadError] = [.other, .cancelled, .interrupted, .hostNotFound, .fileNotFound]
            handler?(.failed(reasons[Int(event.code)], isCommitted: event.flag))
        case .title: handler?(.title(text))
        case .progress: handler?(.progress(event.value))
        case .historyChanged: if event.flag { handler?(.canGoBack(event.code != 0)) }
        case .message:
            handler?(.message(PlatformWebMessage(body: said.flatMap(HostWebText.value), isMainFrame: event.flag, origin: detail.flatMap(HostWebText.origin))))
        case .window: if let url = URL(string: text) { handler?(.newWindow(url)) }
        case .closed: handler?(.closed)
        case .alert: handler?(.alert(text, PlatformReply(fallback: ()) { answer(true) }))
        case .confirm: handler?(.confirm(text, PlatformReply(fallback: false, answer)))
        case .files: handler?(.chooseFiles(multiple: event.flag, folders: false, PlatformReply(fallback: nil) { answer($0?.map(\.absoluteString) ?? []) }))
        case .capture: handler?(.capture(PlatformWebCapture(rawValue: Int(event.code)) ?? .cameraAndMicrophone, PlatformReply(fallback: .ask) { answer($0 == .allow) }))
        case .resource:
            loaders.serve(text, UInt64(event.ticket)) { response in
                answer(response.map { ["status": $0.status, "headers": $0.headers, "body": $0.body.base64EncodedString()] as [String: Any] } ?? [:])
            }
        default: break
        }
    }
}

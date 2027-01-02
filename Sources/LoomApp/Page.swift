import Foundation
import LoomBridge
import LoomCore

public struct PageFailure: Error {
    public enum Reason: String, Sendable {
        case missing, pending, busy, stale, ambiguous, refused, invalid, unavailable, resourceLimit, transport
    }
    public enum Operation: String, Sendable {
        case open, set, replaceRows, reply, deliver, update, present, action, call, needRows
    }
    public enum Retry: Sendable { case never, whenAvailable, newRequest }
    public var retry: Retry {
        switch reason {
        case .pending, .busy, .unavailable: return .whenAvailable
        case .stale, .transport: return .newRequest
        default: return .never
        }
    }
    public let reason: Reason
    public let operation: Operation
    public let value: Value?
    public let request: Request?
    public let ticket: Ticket?
    public init(_ reason: Reason, _ operation: Operation, request: Request? = nil, ticket: Ticket? = nil, value: Value? = nil) {
        self.reason = reason; self.operation = operation; self.request = request; self.ticket = ticket; self.value = value
    }

    package init(_ error: Error?, operation: Operation) {
        let reason: Reason
        switch error ?? LoomBridgeError.failed {
        case LoomPageFailure.absent: reason = .missing
        case LoomPageFailure.busy: reason = .busy
        case LoomPageFailure.pending: reason = .pending
        case LoomPageFailure.stale: reason = .stale
        case LoomPageFailure.ambiguous: reason = .ambiguous
        case LoomPageFailure.invalid: reason = .invalid
        case LoomPageFailure.unavailable: reason = .unavailable
        case let failure as LoomPageFailure where failure.isLimit: reason = .resourceLimit
        case LoomBridgeError.refused: reason = .refused
        default: reason = .transport
        }
        self.init(reason, operation)
    }
}

public protocol PageEvents: AnyObject {
    func ready(_ page: Page)
    func action(_ page: Page, name: String, arguments: [Value])
    func needRows(_ page: Page, list: String, after: RowID?, limit: Int)
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [Value])
    func cancel(_ page: Page, request: Request)
    func mediaNeeded(_ page: Page, ticket: Ticket, source: String, request: MediaRequest)
    func mediaReleased(_ page: Page, ticket: Ticket)
    func failed(_ page: Page, failure: PageFailure)
}

public extension PageEvents {
    func ready(_ page: Page) {}
    func needRows(_ page: Page, list: String, after: RowID?, limit: Int) {}
    func cancel(_ page: Page, request: Request) {}
    func mediaNeeded(_ page: Page, ticket: Ticket, source: String, request: MediaRequest) {}
    func mediaReleased(_ page: Page, ticket: Ticket) {}
    func failed(_ page: Page, failure: PageFailure) {}
}

public final class Destination {
    fileprivate let mount: (Page, DocumentID, [String: Value], Environment) throws -> Void
    package init(_ mount: @escaping (Page, DocumentID, [String: Value], Environment) throws -> Void) { self.mount = mount }
}

public final class Request {
    fileprivate weak var page: Page?
    fileprivate var answer: ((Result<Value, PageFailure>) -> Void)?
    public let kind: LoomFunction.Kind
    fileprivate init(_ page: Page, _ kind: LoomFunction.Kind, _ answer: ((Result<Value, PageFailure>) -> Void)?) {
        self.page = page; self.kind = kind; self.answer = answer
    }
}

public final class Ticket {
    package var provider: LoomImageRequest?
    package var pending: Bool { !attached && finish != nil }
    fileprivate let request: MediaRequest
    fileprivate var finish: ((Media?, LoomPixelImage?, Bool) -> Bool)?
    fileprivate var sent = false, attached = false
    fileprivate init(_ request: MediaRequest, _ finish: @escaping (Media?, LoomPixelImage?, Bool) -> Bool) {
        self.request = request; self.finish = finish
    }
}

public func open(document: DocumentID, in destination: Destination, values: [String: Value], environment: Environment, events: PageEvents) throws -> Page {
    guard Thread.isMainThread else { throw PageFailure(.busy, .open) }
    guard !document.isEmpty, document.utf8.count <= 1024 else { throw PageFailure(.invalid, .open) }
    try environment.validate(.open)
    try Value.checkFields(values, .open)
    return try Page(document, destination, values, environment, events)
}

public final class Page {
    package private(set) weak var events: PageEvents?
    package weak var cancellationEvents: PageEvents?
    package var onLeave: (() -> Void)?
    package private(set) var session: LoomRustSession?
    package var closed: Bool { session == nil }
    private var apply: ((Environment) -> Void)?
    private var tickets: [ObjectIdentifier: Ticket] = [:]
    private var slices: [String: Set<RowID?>] = [:]
    private var unasked: [(Ticket, String)] = []
    private var mounted = false, presented = false, ready = false

    package init(_ document: DocumentID, _ destination: Destination, _ fields: [String: Value], _ environment: Environment, _ events: PageEvents?) throws {
        self.events = events
        do {
            try destination.mount(self, document, fields, environment)
            guard mounted else { throw PageFailure(.unavailable, .open) }
        } catch {
            close()
            throw error
        }
    }

    package func attach(_ session: LoomRustSession, reportsPresentation: Bool = true, update: ((Environment) -> Void)? = nil) throws {
        guard session.pageSession != nil else { throw PageFailure(session.failure, operation: .open) }
        guard !mounted else { throw PageFailure(.ambiguous, .open) }
        mounted = true
        self.session = session
        apply = update
        if session.onPageRetired == nil { session.onPageRetired = { [weak self] in self?.close() } }
        session.onPagePresentation = reportsPresentation ? { [weak self] success in
            guard let self, self.session != nil else { return }
            if success {
                self.askMedia()
                guard !self.presented else { return }
                self.presented = true
                DispatchQueue.main.async { [weak self] in self?.checkReady() }
            } else {
                self.events?.failed(self, failure: PageFailure(.unavailable, .present))
            }
        } : nil
    }

    private func checkReady() {
        guard presented, !ready, session != nil, !tickets.values.contains(where: { !$0.attached }) else { return }
        ready = true
        events?.ready(self)
    }

    public func close() {
        guard Thread.isMainThread else { DispatchQueue.main.async { self.close() }; return }
        guard let active = session else { return }
        if let onLeave { return onLeave() }
        session = nil
        active.onPagePresentation = nil
        if active.answering {
            DispatchQueue.main.async { self.finish(active) }
        } else { finish(active) }
    }

    private func finish(_ active: LoomRustSession) {
        active.retire()
        active.onPageRetired = nil
        for ticket in tickets.values { release(ticket) }
        slices.removeAll()
        apply = nil
    }

    private func current(_ operation: PageFailure.Operation) throws -> LoomRustSession {
        guard Thread.isMainThread else { throw PageFailure(.busy, operation) }
        guard let session else { throw PageFailure(.stale, operation) }
        guard !session.answering, !session.isPreparingLazyRowResource else { throw PageFailure(.busy, operation) }
        return session
    }

    public func set(_ values: [String: Value]) throws { try setFields(values) }

    public enum ScreenMotion {
        case section(duration: TimeInterval?, shift: Double? = nil, curve: String = "easeOut")
        case header(duration: TimeInterval?, curve: String = "easeOut")
    }

    /// Configures this page's installed screen stack, not other windows or the legacy Swift stage.
    public func set(_ motion: ScreenMotion) throws {
        let active = try current(.set)
        let command: [Value] = switch motion {
        case let .section(duration, shift, curve):
            duration.map { ["section", .double($0), shift.map(Value.double) ?? .null, .string(curve)] } ?? ["section", .null]
        case let .header(duration, curve):
            duration.map { ["headerMotion", .double($0), .string(curve)] } ?? ["headerMotion", .null]
        }
        try Value.list(command).checked(.set)
        guard active.request([.string("navigation")] + command)?.isAtEnd == true else { throw PageFailure(active.failure, operation: .set) }
    }

    package func setFields(_ values: [String: Value], ignoringMissing: Bool = false) throws {
        let active = try current(.set)
        if !ignoringMissing { try Value.checkFields(values, .set) }
        func change(_ name: String, _ value: Value) throws -> [Value]? {
            if let slot = active.document.slot(named: name) { return [.int(0), .int(slot), value] }
            if ignoringMissing { return nil }
            throw PageFailure(.missing, .set)
        }
        let event: [Value]
        if values.count == 1, let (name, value) = values.first { event = try change(name, value) ?? [] }
        else { event = try values.compactMap { try change($0, $1).map(Value.list) } }
        if event.isEmpty { return }
        guard active.deliver(event) != nil else { throw PageFailure(active.failure, operation: .set) }
        for list in slices.keys where values[Self.root(list)] != nil { slices[list] = nil }
    }

    private static func root(_ list: String) -> String { list.firstIndex(of: ".").map { String(list[..<$0]) } ?? list }

    public func replaceRows(_ list: String, after: RowID?, removing: [RowID], inserting: [Row]) throws {
        let active = try current(.replaceRows)
        let root = Self.root(list)
        guard let slot = active.document.slot(named: root) else { throw PageFailure(.missing, .replaceRows) }
        let field = root == list ? nil : String(list.dropFirst(root.count + 1))
        switch inserting.first {
        case .none, .keyed:
            guard Set(removing).count == removing.count else { throw PageFailure(.ambiguous, .replaceRows) }
            let rows = try inserting.map { row -> Value in
                guard case let .keyed(key, value) = row else { throw PageFailure(.invalid, .replaceRows) }
                if field == nil { return .record(["id": .string(key), "value": value]) }
                guard case let .record(fields) = value, fields["id"] == .string(key) else { throw PageFailure(.invalid, .replaceRows) }
                return value
            }
            let change = Value.list([.int(5), after.map(Value.string) ?? .null, .list(removing.map(Value.string)), .list(rows)])
            try change.checked(.replaceRows)
            guard active.deliver([.int(7), .int(slot), field.map(Value.string) ?? .null, .null, .list([change])]) != nil else {
                throw PageFailure(active.failure, operation: .replaceRows)
            }
        default:
            guard removing.isEmpty else { throw PageFailure(.invalid, .replaceRows) }
            if let after, slices[list]?.contains(after) != true { throw PageFailure(.stale, .replaceRows) }
            let event = LoomRustSession.listEvent(slot, field, inserting)
            try Value.list(event).checked(.replaceRows)
            guard active.applyListOps(slot: slot, field: field, inserting, event: event) else { throw PageFailure(active.failure, operation: .replaceRows) }
        }
        slices[list]?.remove(after)
        if slices[list]?.isEmpty == true { slices[list] = nil }
    }

    public func reply(to request: Request, result: Result<Value, PageFailure>) throws {
        _ = try current(.reply)
        guard request.page === self, let answer = request.answer else { throw PageFailure(.stale, .reply, request: request) }
        switch result {
        case let .success(value):
            try value.checked(.reply)
            if request.kind != .source { request.answer = nil }
            answer(result)
        case let .failure(error):
            try error.value?.checked(.reply)
            request.answer = nil
            answer(.failure(PageFailure(error.reason, .reply, request: request, value: error.value)))
        }
    }

    package func deliver(_ ticket: Ticket, picture: LoomPixelImage?, animated: Bool) {
        guard let finish = ticket.finish, session != nil else { return }
        if let picture {
            guard picture.width > 0, picture.height > 0, picture.width <= LoomRuntimeLimits.bitmapPixels / picture.height,
                  picture.bytesPerRow > 0, picture.bytesPerRow <= 4 * LoomRuntimeLimits.bitmapPixels / picture.height else {
                try? deliver(ticket, result: .failure(PageFailure(.invalid, .deliver)))
                return
            }
        }
        _ = finish(nil, picture, animated)
        if picture != nil, !ticket.attached { ticket.attached = true; checkReady() }
    }

    public func deliver(_ ticket: Ticket, result: Result<Media, PageFailure>) throws {
        _ = try current(.deliver)
        guard tickets[ObjectIdentifier(ticket)] === ticket, let finish = ticket.finish else { throw PageFailure(.stale, .deliver, ticket: ticket) }
        if case let .success(media) = result, media.version != ticket.request.version {
            throw PageFailure(.stale, .deliver, ticket: ticket)
        }
        ticket.finish = nil
        switch result {
        case let .failure(error):
            _ = finish(nil, nil, false)
            events?.failed(self, failure: PageFailure(error.reason, .deliver, ticket: ticket))
        case let .success(media):
            guard media.fits(ticket.request), finish(media, nil, false) else {
                _ = finish(nil, nil, false)
                let failure = PageFailure(.invalid, .deliver, ticket: ticket)
                events?.failed(self, failure: failure)
                throw failure
            }
            ticket.attached = true
            checkReady()
        }
    }

    public func update(_ environment: Environment) throws {
        try updateHost {
            try environment.validate(.update)
            apply?(environment)
        }
    }

    package func updateHost(_ changes: () throws -> Void) throws {
        _ = try current(.update)
        try changes()
    }

    package func sourceFailed(_ error: PageFailure) { events?.failed(self, failure: error) }

    package func emit(_ name: String, _ args: [Value]) {
        guard session != nil else { return }
        if name == "needRows", args.count == 3, let list = args[0].asString, let limit = args[2].asInt,
           args[1].isNull || args[1].asString != nil {
            needRows(list, after: args[1].asString, limit: limit)
        } else { events?.action(self, name: name, arguments: args) }
    }

    package func needRows(_ list: String, after: RowID?, limit: Int) {
        guard let session, session.document.slot(named: Self.root(list)) != nil, (1...4096).contains(limit) else {
            if session != nil { events?.failed(self, failure: PageFailure(.invalid, .needRows)) }
            return
        }
        if slices[list, default: []].insert(after).inserted { events?.needRows(self, list: list, after: after, limit: limit) }
    }

    @discardableResult package func call(_ name: String, _ args: [Value], _ kind: LoomFunction.Kind, answer: ((Result<Value, PageFailure>) -> Void)? = nil) -> () -> Void {
        guard session != nil, let split = name.lastIndex(of: "."), let events else {
            answer?(.failure(PageFailure(.unavailable, .call)))
            return {}
        }
        let request = Request(self, kind, answer)
        events.call(self, request: request, library: String(name[..<split]), function: String(name[name.index(after: split)...]), arguments: args)
        return { [weak self] in
            guard let self, request.page === self else { return }
            request.answer = nil
            request.page = nil
            (self.events ?? self.cancellationEvents)?.cancel(self, request: request)
        }
    }

    package func media(_ source: String, request: MediaRequest, finish: @escaping (Media?, LoomPixelImage?, Bool) -> Bool) -> () -> Void {
        let ticket = Ticket(request, finish)
        tickets[ObjectIdentifier(ticket)] = ticket
        unasked.append((ticket, source))
        DispatchQueue.main.async { [weak self] in self?.askMedia() }
        return { [weak self] in self?.release(ticket) }
    }

    private func askMedia() {
        let asked = unasked
        unasked = []
        for (ticket, source) in asked where session != nil && ticket.finish != nil {
            ticket.sent = true
            events?.mediaNeeded(self, ticket: ticket, source: source, request: ticket.request)
        }
    }

    package func replacePictures() {
        presented = false
        for ticket in tickets.values { release(ticket) }
    }

    private func release(_ ticket: Ticket) {
        if !Thread.isMainThread || session?.answering == true {
            DispatchQueue.main.async { self.release(ticket) }
            return
        }
        guard tickets.removeValue(forKey: ObjectIdentifier(ticket)) != nil else { return }
        ticket.finish = nil
        if ticket.sent { events?.mediaReleased(self, ticket: ticket) }
        checkReady()
    }
}

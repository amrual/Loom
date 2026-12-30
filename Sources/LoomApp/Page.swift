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
    public let request: Request?
    public let ticket: Ticket?
    public init(_ reason: Reason, _ operation: Operation, request: Request? = nil, ticket: Ticket? = nil) {
        self.reason = reason; self.operation = operation; self.request = request; self.ticket = ticket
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

public final class Destination {
    fileprivate let mount: (Page, DocumentID, [String: Value], Environment) throws -> Void
    package init(_ mount: @escaping (Page, DocumentID, [String: Value], Environment) throws -> Void) { self.mount = mount }
}

public final class Request {
    fileprivate weak var page: Page?
    fileprivate var answer: ((Result<Value, PageFailure>) -> Void)?
    fileprivate init() {}
}

public final class Ticket {
    fileprivate let request: MediaRequest
    fileprivate var finish: ((Media?) -> Bool)?
    fileprivate var sent = false
    fileprivate var attached = false
    fileprivate init(_ request: MediaRequest, _ finish: @escaping (Media?) -> Bool) {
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
    private weak var events: PageEvents?
    private var session: LoomRustSession?
    package var closed: Bool { session == nil }
    private var apply: ((Environment) -> Void)?
    private var tickets: [ObjectIdentifier: Ticket] = [:]
    private var slices: [String: Set<RowID?>] = [:]
    private var mounted = false
    private var presented = false
    private var ready = false

    package init(_ document: DocumentID, _ destination: Destination, _ fields: [String: Value], _ environment: Environment, _ events: PageEvents) throws {
        guard Thread.isMainThread else { throw PageFailure(.busy, .open) }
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
        session.onPageRetired = { [weak self] in self?.close() }
        session.onPagePresentation = reportsPresentation ? { [weak self] success in
            guard let self, self.session != nil else { return }
            if success {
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
        session = nil
        active.onPageRetired = nil
        active.onPagePresentation = nil
        if active.answering {
            DispatchQueue.main.async { self.finish(active) }
        } else { finish(active) }
    }

    private func finish(_ active: LoomRustSession) {
        active.retire()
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

    public func set(_ values: [String: Value]) throws {
        _ = try current(.set)
        try Value.checkFields(values, .set)
        try setFields(values)
    }

    package func setFields(_ values: [String: Value], ignoringMissing: Bool = false) throws {
        let active = try current(.set)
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
        for key in values.keys { slices[key] = nil }
    }

    public func replaceRows(_ list: String, after: RowID?, removing: [RowID], inserting: [Row]) throws {
        let active = try current(.replaceRows)
        guard let slot = active.document.slot(named: list) else { throw PageFailure(.missing, .replaceRows) }
        guard Set(removing).count == removing.count else { throw PageFailure(.ambiguous, .replaceRows) }
        let rows = inserting.map { Value.record(["id": .string($0.key), "value": $0.value]) }
        let change = Value.list([.int(5), after.map(Value.string) ?? .null, .list(removing.map(Value.string)), .list(rows)])
        try change.checked(.replaceRows)
        guard active.deliver([.int(7), .int(slot), .null, .null, .list([change])]) != nil else {
            throw PageFailure(active.failure, operation: .replaceRows)
        }
        slices[list]?.remove(after)
    }

    public func reply(to request: Request, result: Result<Value, PageFailure>) throws {
        _ = try current(.reply)
        guard request.page === self, let answer = request.answer else { throw PageFailure(.stale, .reply, request: request) }
        let checked: Result<Value, PageFailure>
        switch result {
        case let .success(value):
            try value.checked(.reply)
            checked = result
        case let .failure(error): checked = .failure(PageFailure(error.reason, .reply, request: request))
        }
        request.answer = nil
        answer(checked)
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
            _ = finish(nil)
            events?.failed(self, failure: PageFailure(error.reason, .deliver, ticket: ticket))
        case let .success(media):
            let spec = ticket.request
            guard media.format == spec.format, media.width > 0, media.width <= spec.width,
                  media.height > 0, media.height <= spec.height, media.stride >= media.width * 4,
                  media.pixels.count <= 4 * LoomRuntimeLimits.bitmapPixels, media.stride <= media.pixels.count / media.height,
                  media.stride * media.height == media.pixels.count, finish(media) else {
                _ = finish(nil)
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
        guard let session, session.document.slot(named: list) != nil, (1...4096).contains(limit) else {
            if session != nil { events?.failed(self, failure: PageFailure(.invalid, .needRows)) }
            return
        }
        if slices[list, default: []].insert(after).inserted { events?.needRows(self, list: list, after: after, limit: limit) }
    }

    package func call(_ name: String, _ args: [Value], answer: @escaping (Result<Value, PageFailure>) -> Void) -> () -> Void {
        guard session != nil, let split = name.lastIndex(of: "."), let events else {
            answer(.failure(PageFailure(.unavailable, .call)))
            return {}
        }
        let request = Request()
        request.page = self
        request.answer = answer
        events.call(self, request: request, library: String(name[..<split]), function: String(name[name.index(after: split)...]), arguments: args)
        return { [weak self] in
            guard let self, request.page === self else { return }
            request.answer = nil
            request.page = nil
            self.events?.cancel(self, request: request)
        }
    }

    package func media(_ source: String, request: MediaRequest, finish: @escaping (Media?) -> Bool) -> () -> Void {
        let ticket = Ticket(request, finish)
        tickets[ObjectIdentifier(ticket)] = ticket
        DispatchQueue.main.async { [weak self] in
            guard let self, self.session != nil, ticket.finish != nil else { return }
            ticket.sent = true
            self.events?.mediaNeeded(self, ticket: ticket, source: source, request: request)
        }
        return { [weak self] in self?.release(ticket) }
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

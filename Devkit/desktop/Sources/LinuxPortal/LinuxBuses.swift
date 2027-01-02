import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public final class HostPortalBus: PortalScreenCastBus, @unchecked Sendable {
    static let shared = HostPortalBus()

    private let lock = NSLock()
    private let post: ((UInt32) -> Void)?
    private var name = ""
    private var isConnected = false
    private let replies = HostReplies<LoomPortalEvent>()
    private let settings = HostEventObservers<LoomPortalEvent>()

    init(connected: Bool = false, post: ((UInt32) -> Void)? = nil) {
        self.isConnected = connected
        self.post = post
    }

    public static func connect() -> HostPortalBus? {
        loom_portal_connect { HostPortalBus.shared.receive($0) } ? shared : nil
    }

    public var uniqueName: String { lock.withLock { name } }
    public var observationCount: Int { replies.count }

    func watchNetwork(_ handler: @escaping (LoomPortalNetwork?) -> Void) -> PlatformObservation {
        guard let id = lock.withLock({ isConnected ? replies.add { _ in } : nil }) else {
            handler(nil)
            HostMainQueue.wake()
            return PlatformBlockObservation {}
        }
        replies.remove(id)
        let listening = settings.add { event in
            guard event.id == id else { return }
            handler(event.code == 0 ? event.network : nil)
            HostMainQueue.wake()
        }
        if let post { post(id) } else { loom_portal_network(id) }
        return PlatformBlockObservation {
            listening.cancel()
            loom_portal_cancel(id)
        }
    }

    public func availableSourceTypes(reply: @escaping (UInt32?) -> Void) {
        ask({ reply($0.code == 0 ? $0.value : nil); HostMainQueue.wake() }) { loom_portal_screencast($0) }
    }

    private static func failedEvent() -> LoomPortalEvent {
        var event = LoomPortalEvent()
        event.kind = .replied
        event.code = .max
        return event
    }

    @discardableResult
    func ask(_ reply: @escaping (LoomPortalEvent) -> Void, _ send: (UInt32) -> Void) -> UInt32? {
        guard let id = lock.withLock({ isConnected ? replies.add(reply) : nil }) else {
            reply(Self.failedEvent())
            HostMainQueue.wake()
            return nil
        }
        if let post { post(id) } else { send(id) }
        return id
    }

    func cancelReply(_ id: UInt32) -> Bool {
        replies.remove(id) != nil
    }

    func receive(_ event: LoomPortalEvent) {
        switch event.kind {
        case .connected: lock.withLock { (name, isConnected) = (event.string, true) }
        case .replied: replies.answer(event.id, event)
        case .lost:
            let pending = lock.withLock {
                isConnected = false
                return replies.removeAll()
            }
            let failed = Self.failedEvent()
            pending.forEach { $0(failed) }
            if !pending.isEmpty { HostMainQueue.wake() }
        case .networkChanged: settings.notify(event)
        default: break
        }
    }
}

public final class HostLocation: PlatformLocation {
    private let bus: HostPortalBus
    private let deliver: (@escaping () -> Void) -> Void
    private let cancelRequest: (UInt32) -> Void

    init(bus: HostPortalBus, deliver: @escaping (@escaping () -> Void) -> Void = HostMainQueue.async, cancel: @escaping (UInt32) -> Void = loom_portal_cancel) {
        self.bus = bus
        self.deliver = deliver
        self.cancelRequest = cancel
    }

    public func requestFix(accuracy: PlatformLocationAccuracy, completion: @escaping (Result<PlatformLocationFix, PlatformLocationError>) -> Void) -> PlatformObservation {
        let pending = PendingLocationRequest<Result<PlatformLocationFix, PlatformLocationError>>(onMain: deliver, completion: completion)
        let level: UInt32 = accuracy == .street ? 4 : 3
        let id = bus.ask({ event in pending.finish(Self.result(from: event)) }) { loom_portal_location($0, level) }
        return PlatformBlockObservation { [weak bus, cancelRequest] in
            pending.cancel()
            if let id, bus?.cancelReply(id) == true { cancelRequest(id) }
        }
    }

    static func result(from event: LoomPortalEvent) -> Result<PlatformLocationFix, PlatformLocationError> {
        switch event.code {
        case 0:
            let place = event.place
            let date = place.dated ? Date(timeIntervalSince1970: Double(place.seconds) + Double(min(place.microseconds, 999_999)) / 1_000_000) : Date()
            return PlatformLocationFix(
                latitude: place.latitude, longitude: place.longitude, accuracy: place.accuracy,
                altitude: place.altitude.known ? place.altitude.value : nil,
                course: place.heading.known ? place.heading.value : nil,
                speed: place.speed.known ? place.speed.value : nil, date: date
            ).map(Result.success) ?? .failure(.unavailable)
        case 1: return .failure(.denied)
        case 2: return .failure(.disabled)
        default: return .failure(.unavailable)
        }
    }
}

enum HostFilePanels {
    static func make(
        bus: HostPortalBus,
        deliver: @escaping (@escaping () -> Void) -> Void = HostMainQueue.async,
        cancel: @escaping (UInt32) -> Void = loom_portal_cancel
    ) -> DesktopFilePanels {
        func safe(_ text: String?) -> String {
            text.flatMap { $0.utf8.contains(0) ? nil : $0 } ?? ""
        }
        func start<Value>(
            save: Bool, multiple: Bool, directory: Bool, host: PlatformPanelHost,
            title: String?, prompt: String?, folder: URL?, name: String, filters: String,
            panel: DesktopFilePanel<Value>,
            map: @escaping (LoomPortalEvent) -> PlatformPanelResult<Value>
        ) {
            let modal: Bool = switch host { case .floating, .above: false; case .sheet, .modal: true }
            let parent: String = if case let .sheet(window) = host, let window = window as? PortalParentWindow { safe(window.portalIdentifier) } else { "" }
            let id = bus.ask({ event in panel.complete(map(event)) }) { id in
                loom_portal_dialog(id, save, modal, multiple, directory, parent, safe(title), safe(prompt), safe(folder?.absoluteString), name.replacingOccurrences(of: "\0", with: "_"), filters)
            }
            if let id {
                panel.setCancelHandler { [weak bus] in
                    if bus?.cancelReply(id) == true { cancel(id) }
                }
            }
        }
        return DesktopFilePanels(
            deliver: deliver,
            observeParentClose: { ($0 as? PortalParentWindow)?.observeClose($1) },
            startOpen: { request, host, panel in
                let directory = request.canChooseDirectories && !request.canChooseFiles
                let filters = encodeFilters(directory: directory, extensions: request.allowedFileExtensions, contentTypes: request.allowedContentTypeIdentifiers)
                start(save: false, multiple: request.allowsMultipleSelection, directory: directory, host: host,
                      title: request.message, prompt: request.prompt, folder: request.directoryURL, name: "", filters: filters, panel: panel) {
                    filesResult(from: $0, isDirectory: directory)
                }
            },
            startSave: { request, host, panel in
                let filters = encodeFilters(directory: false, extensions: request.allowedFileExtensions, contentTypes: nil)
                start(save: true, multiple: false, directory: false, host: host,
                      title: request.message, prompt: request.prompt, folder: request.directoryURL, name: request.nameFieldStringValue, filters: filters, panel: panel) {
                    fileResult(from: $0)
                }
            }
        )
    }

    static func encodeFilters(directory: Bool, extensions: [String]?, contentTypes: [String]?) -> String {
        guard !directory else { return "" }
        if let extensions {
            return extensions.filter { !$0.contains("\n") && !$0.utf8.contains(0) }.map { "e:" + $0 }.joined(separator: "\n")
        }
        if let contentTypes {
            return contentTypes.map { $0.contains("\n") || $0.utf8.contains(0) ? "t:invalid" : "t:" + $0 }.joined(separator: "\n")
        }
        return ""
    }

    static func filesResult(from event: LoomPortalEvent, isDirectory: Bool) -> PlatformPanelResult<[URL]> {
        switch event.code {
        case 0:
            let urls = event.texts.map { URL(fileURLWithPath: $0, isDirectory: isDirectory) }
            return urls.isEmpty ? .failed : .chosen(urls)
        case 1: return .cancelled
        default: return .failed
        }
    }

    static func fileResult(from event: LoomPortalEvent) -> PlatformPanelResult<URL> {
        switch filesResult(from: event, isDirectory: false) {
        case let .chosen(urls): return urls.count == 1 ? .chosen(urls[0]) : .failed
        case .cancelled: return .cancelled
        case .failed: return .failed
        }
    }
}

public final class HostCapturePermissions: PlatformCapturePermissions {
    private let bus: HostPortalBus?
    private let base: PlatformCapturePermissions?
    private let deliver: (@escaping () -> Void) -> Void
    private let lock = NSLock()
    private var camera = PlatformPermissionStatus.undetermined

    init(bus: HostPortalBus?, base: PlatformCapturePermissions? = nil, deliver: @escaping (@escaping () -> Void) -> Void = HostMainQueue.async) {
        self.bus = bus
        self.base = base
        self.deliver = deliver
    }

    public func status(of device: PlatformCaptureDevice) -> PlatformPermissionStatus {
        guard device != .audio else { return .granted }
        guard bus != nil else { return base?.status(of: device) ?? .undetermined }
        return lock.withLock { camera }
    }

    public func request(_ device: PlatformCaptureDevice, completion: @escaping (_ granted: Bool) -> Void) {
        guard device != .audio else { return deliver { completion(true) } }
        guard let bus else {
            guard let base else { return deliver { completion(false) } }
            return base.request(device, completion: completion)
        }
        if lock.withLock({ camera == .granted }) { return deliver { completion(true) } }
        bus.ask({ [weak self, deliver] event in
            let status: PlatformPermissionStatus = switch event.code {
            case 0: .granted
            case 1: .denied
            default: .undetermined
            }
            if let self { self.lock.withLock { self.camera = status } }
            deliver { completion(status == .granted) }
        }) { loom_portal_access_camera($0) }
    }
}

private extension LoomPortalEvent {
    var string: String { text.map { String(cString: $0) } ?? "" }
    var texts: [String] { items.data == nil ? [] : (0..<items.length).map { String(cString: loom_portal_item(items, $0).text) } }
}

public final class HostNotifications: PlatformNotifications {
    private final class Slot {
        weak var center: HostNotifications?
        init(_ center: HostNotifications) { self.center = center }
    }

    enum ServerState {
        case connecting
        case ready
        case unavailable
    }

    private static let lock = NSRecursiveLock()
    private static var centers: [UInt32: Slot] = [:]

    private let connection: UInt32
    private var state: ServerState
    private var categories: [String: PlatformNotificationReplyAction] = [:]
    private var waitingAuth: [(PlatformNotificationAuthorization) -> Void] = []
    private var records: [UInt64: PlatformDeliveredNotification] = [:]
    private var completions: [UInt64: (Error?) -> Void] = [:]
    private var pendingTickets: [UInt64] = []
    private var deliveredTickets: [UInt64] = []
    private var quitting: PlatformObservation?
    private var hasQuit = false
    private let sendPost: ((LoomNotificationPost, [UInt8], [UInt8]) -> LoomNotificationSendResult)?

    public weak var delegate: PlatformNotificationsDelegate?

    init(
        connection: UInt32 = 0,
        state: ServerState = .connecting,
        sendPost: ((LoomNotificationPost, [UInt8], [UInt8]) -> LoomNotificationSendResult)? = nil
    ) {
        self.connection = connection
        self.state = state
        self.sendPost = sendPost
    }

    deinit {
        let (work, quit) = Self.lock.withLock { () -> ((() -> Void)?, PlatformObservation?) in
            let quit = quitting
            quitting = nil
            return (reset(clearCenter: false), quit)
        }
        quit?.cancel()
        if let work { HostMainQueue.async(work) }
    }

    public static func connect() -> HostNotifications? {
        lock.withLock {
            let connection = loom_notifications_connect { event in
                HostNotifications.lock.withLock { HostNotifications.centers[event.connection]?.center }?.receive(event)
            }
            guard connection != 0 else { return nil }
            if let existing = centers[connection]?.center { return existing }
            let center = HostNotifications(connection: connection, state: .connecting)
            centers[connection] = Slot(center)
            return center
        }
    }

    public var isSupported: Bool { Self.lock.withLock { state != .unavailable } }
    var pendingCompletionCount: Int { Self.lock.withLock { completions.count } }
    var waitingAuthCount: Int { Self.lock.withLock { waitingAuth.count } }
    var recordCount: Int { Self.lock.withLock { records.count } }

    public func setCategories(_ categories: [PlatformNotificationCategory]) {
        Self.lock.withLock {
            limitToThisRun()
            self.categories = categories.reduce(into: [:]) { $0[$1.identifier] = $1.reply }
        }
    }

    public func requestAuthorization(_ completion: @escaping (Bool) -> Void) {
        authorizationStatus { completion($0 == .authorized) }
    }

    public func authorizationStatus(_ completion: @escaping (PlatformNotificationAuthorization) -> Void) {
        let immediate: PlatformNotificationAuthorization? = Self.lock.withLock {
            if hasQuit { return .unsupported }
            switch state {
            case .connecting:
                waitingAuth.append(completion)
                return nil
            case .ready: return .authorized
            case .unavailable: return .unsupported
            }
        }
        if let immediate { HostMainQueue.async { completion(immediate) } }
    }

    public func soundsEnabled(_ completion: @escaping (Bool) -> Void) { requestAuthorization(completion) }

    public func post(_ request: PlatformNotificationRequest, completion: ((Error?) -> Void)?) {
        let picture: (width: UInt32, height: UInt32, pixels: [UInt8]) =
            if let image = request.image, let width = UInt32(exactly: image.width), let height = UInt32(exactly: image.height),
               let pixels = image.pixels?.premultipliedRGBA {
                (width, height, [UInt8](pixels))
            } else {
                (0, 0, [])
            }
        let immediateError: DesktopNotificationError? = Self.lock.withLock {
            guard !hasQuit else { return .cancelled }
            limitToThisRun()
            let reply = request.categoryIdentifier.flatMap { categories[$0] }
            var text: [UInt8] = []
            func pack(_ value: String) -> LoomNotificationRange {
                let start = text.count
                text.append(contentsOf: value.utf8)
                return LoomNotificationRange(start: start, end: text.count)
            }
            func packOptional(_ value: String?) -> (Bool, LoomNotificationRange) {
                value.map { (true, pack($0)) } ?? (false, LoomNotificationRange(start: 0, end: 0))
            }
            let identifier = pack(request.identifier)
            let title = pack(request.title)
            let (hasSubtitle, subtitle) = packOptional(request.subtitle)
            let body = pack(request.body)
            let (hasSound, sound) = packOptional(request.soundName)
            let (hasDismiss, dismiss) = packOptional(request.dismissButtonTitle)
            let empty = LoomNotificationRange(start: 0, end: 0)
            let account = request.userInfo["accountId"] as? Int64
            var post = LoomNotificationPost(
                has_account: account != nil,
                account: account ?? 0,
                identifier: identifier,
                title: title,
                subtitle: subtitle,
                body: body,
                sound: sound,
                dismiss: dismiss,
                reply_title: reply.map { pack($0.title) } ?? empty,
                reply_placeholder: reply.map { pack($0.placeholder) } ?? empty,
                reply_submit: reply.map { pack($0.buttonTitle) } ?? empty,
                has_subtitle: hasSubtitle,
                has_sound: hasSound,
                has_dismiss: hasDismiss,
                has_reply: reply != nil,
                image_width: picture.width,
                image_height: picture.height
            )
            let result = sendPost?(post, text, picture.pixels)
                ?? loom_notifications_send_bytes(connection, &post, text, text.count, picture.pixels, picture.pixels.count)
            guard result.status == .ok, result.ticket != 0 else { return Self.error(for: result.status) ?? .rejected }
            records[result.ticket] = PlatformDeliveredNotification(identifier: request.identifier, userInfo: request.userInfo)
            if let completion { completions[result.ticket] = completion }
            return nil
        }
        if let immediateError, let completion { HostMainQueue.async { completion(immediateError) } }
    }

    public func delivered(_ completion: @escaping ([PlatformDeliveredNotification]) -> Void) { items(for: \.deliveredTickets, completion) }
    public func pending(_ completion: @escaping ([PlatformDeliveredNotification]) -> Void) { items(for: \.pendingTickets, completion) }
    public func removeDelivered(identifiers: [String]) { remove(identifiers, loom_notifications_remove_delivered) }
    public func removePending(identifiers: [String]) { remove(identifiers, loom_notifications_remove_pending) }

    func shutdown() {
        let shouldClear = Self.lock.withLock { () -> Bool in
            guard !hasQuit else { return false }
            hasQuit = true
            return connection != 0
        }
        if shouldClear {
            Self.lock.withLock { loom_notifications_remove_shown(connection) }
        }
    }

    private func items(for tickets: KeyPath<HostNotifications, [UInt64]>, _ completion: @escaping ([PlatformDeliveredNotification]) -> Void) {
        let items = Self.lock.withLock { hasQuit ? [] : self[keyPath: tickets].compactMap { records[$0] } }
        HostMainQueue.async { completion(items) }
    }

    private func remove(_ identifiers: [String], _ call: @convention(c) (UInt32, LoomNotificationBytes) -> Void) {
        guard !identifiers.isEmpty else { return }
        let bytes = Self.encodeIdentifiers(identifiers)
        Self.lock.withLock {
            guard !hasQuit, connection != 0 else { return }
            loom_notifications_remove(call, connection, bytes, bytes.count)
        }
    }

    private func reset(clearCenter: Bool) -> (() -> Void)? {
        if clearCenter, Self.centers[connection]?.center === self {
            Self.centers[connection] = nil
        } else if !clearCenter, connection != 0, Self.centers[connection]?.center == nil {
            Self.centers[connection] = nil
        }
        let waiting = waitingAuth
        waitingAuth = []
        let pending = completions.sorted { $0.key < $1.key }.map(\.value)
        completions = [:]
        records = [:]
        pendingTickets = []
        deliveredTickets = []
        guard !waiting.isEmpty || !pending.isEmpty else { return nil }
        return {
            waiting.forEach { $0(.unsupported) }
            pending.forEach { $0(DesktopNotificationError.cancelled) }
        }
    }

    private func flushAuth(_ authorization: PlatformNotificationAuthorization) -> (() -> Void)? {
        let waiting = waitingAuth
        waitingAuth = []
        return waiting.isEmpty ? nil : { waiting.forEach { $0(authorization) } }
    }

    private func notify(_ ticket: UInt64, _ action: @escaping (PlatformNotificationsDelegate, PlatformDeliveredNotification) -> Void) -> (() -> Void)? {
        guard let notification = records[ticket] else { return nil }
        return { [weak self] in
            if let delegate = self?.delegate { action(delegate, notification) }
        }
    }

    private func limitToThisRun() {
        guard quitting == nil else { return }
        quitting = NotificationCenter.default.observe([Platform.current.application.notification(.willTerminate)]) { [weak self] in
            self?.shutdown()
        }
    }

    private static func encodeIdentifiers(_ identifiers: [String]) -> [UInt8] {
        identifiers.reduce(into: []) { bytes, identifier in
            bytes.append(contentsOf: identifier.utf8)
            bytes.append(0xFF)
        }
    }

    private static func error(for status: LoomNotificationStatus) -> DesktopNotificationError? {
        switch status {
        case .ok: nil
        case .unavailable: .unavailable
        case .rejected: .rejected
        case .cancelled: .cancelled
        }
    }

    func receive(_ event: LoomNotificationEvent) {
        let text = event.text.map { String(cString: $0) } ?? ""
        let work: (() -> Void)? = Self.lock.withLock {
            switch event.kind {
            case .connecting:
                state = .connecting
                return nil
            case .ready:
                state = .ready
                return flushAuth(.authorized)
            case .unavailable:
                state = .unavailable
                return flushAuth(.unsupported)
            case .completed:
                guard let completion = completions.removeValue(forKey: event.ticket) else { return nil }
                let error = Self.error(for: event.status)
                return { completion(error) }
            case .delivered: return notify(event.ticket) { $0.platformNotificationDelivered($1) }
            case .opened: return notify(event.ticket) { $0.platformNotification($1, didReceive: .opened) }
            case .dismissed: return notify(event.ticket) { $0.platformNotification($1, didReceive: .dismissedWithButton) }
            case .replied: return notify(event.ticket) { $0.platformNotification($1, didReceive: .replied(text)) }
            case .released:
                records.removeValue(forKey: event.ticket)
                return nil
            case .sync:
                pendingTickets = event.tickets.map { data in (0..<event.pending_count).map { data[$0] } } ?? []
                deliveredTickets = event.tickets.map { data in (0..<event.delivered_count).map { data[event.pending_count + $0] } } ?? []
                return nil
            case .lost:
                state = .unavailable
                return reset(clearCenter: true)
            }
        }
        if let work { HostMainQueue.async(work) }
    }
}

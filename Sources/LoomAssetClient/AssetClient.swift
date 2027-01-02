import Foundation
import LoomAssetWire

public protocol LoomAssetWireTransport: AnyObject {
    var recoversItself: Bool { get }
    func start(onDisconnect: @escaping () -> Void)
    func send(_ request: Data, completion: @escaping (Data?) -> Void)
    func invalidate()
}

public extension LoomAssetWireTransport {
    var recoversItself: Bool { false }
}

public final class LoomAssetClient {
    private static let sharedLock = NSLock()
    private static var installed = LoomAssetClient { nil }

    public static var shared: LoomAssetClient {
        sharedLock.withLock { installed }
    }

    public static func install(_ client: LoomAssetClient) {
        sharedLock.withLock { installed = client }
    }

    public enum Failure: Error, Equatable {
        case malformed
        case invalidReply
        case unavailable
        case busy
    }

    private let makeTransport: () -> LoomAssetWireTransport?
    private let lock = NSLock()
    private var transport: LoomAssetWireTransport?
    private var generation: UInt64 = 0
    private var nextRequestId: UInt64 = 0
    private var requests = 0
    private var pendingBytes = 0
    private var reconnectAfter = DispatchTime.now()

    private init(makeTransport: @escaping () -> LoomAssetWireTransport?) {
        self.makeTransport = makeTransport
    }

    public static func wire(_ makeTransport: @escaping () -> LoomAssetWireTransport?) -> LoomAssetClient {
        LoomAssetClient(makeTransport: makeTransport)
    }

    public func files(_ input: Data, operation: LoomAssetServiceInterface.Operation) throws -> [String: Data] {
        guard operation.valueLimits == nil else { throw Failure.malformed }
        guard case let .files(files) = try request(input, operation: operation) else { throw Failure.invalidReply }
        return files
    }

    public func value(_ input: Data, operation: LoomAssetServiceInterface.Operation) throws -> LoomAssetValue {
        guard operation.valueLimits != nil else { throw Failure.malformed }
        guard case let .value(value) = try request(input, operation: operation) else { throw Failure.invalidReply }
        return value
    }

    private func request(_ input: Data, operation: LoomAssetServiceInterface.Operation) throws -> LoomAssetDecodedOutput {
        guard !Thread.isMainThread else { throw Failure.unavailable }
        guard !input.isEmpty, input.count <= operation.maxInputBytes else { throw Failure.malformed }
        let deadline = DispatchTime.now() + operation.totalSeconds
        let reservedBytes = input.count + operation.replyBytes(forInput: input.count)
        let (activeTransport, activeGeneration, requestId) = try reserve(reservedBytes)
        defer { release(reservedBytes) }
        guard let frame = LoomAssetWireMessage.encodeRequest(input, operation: operation,
                                                             requestId: requestId, generation: activeGeneration) else {
            throw Failure.malformed
        }
        let result = Reply()
        activeTransport.send(frame) { responseData in
            guard let responseData else {
                result.resolve(.failure(.unavailable))
                return
            }
            switch LoomAssetWireMessage.decodeReply(responseData, expectedOperation: operation,
                                                    requestId: requestId, generation: activeGeneration) {
            case let .success(output)?: result.resolve(.success(output))
            case .status(.malformed)?: result.resolve(.failure(.malformed))
            case .status(.busy)?: result.resolve(.failure(.busy))
            case .status(.unavailable)?: result.resolve(.failure(.unavailable))
            case .status(.success)?, nil: result.resolve(.failure(.invalidReply))
            }
        }
        guard let outcome = result.wait(until: deadline) else {
            invalidate(activeTransport, retryDelay: 2)
            throw Failure.unavailable
        }
        if case .failure(.invalidReply) = outcome {
            invalidate(activeTransport, retryDelay: 2)
        } else if case .failure(.unavailable) = outcome {
            invalidate(activeTransport, retryDelay: 1)
        }
        let output = try outcome.get()
        guard lock.withLock({ transport === activeTransport && generation == activeGeneration }) else {
            throw Failure.unavailable
        }
        return output
    }

    private func reserve(_ count: Int) throws -> (LoomAssetWireTransport, UInt64, UInt64) {
        try lock.withLock {
            guard requests < LoomAssetServiceInterface.maxRequests,
                  count <= LoomAssetServiceInterface.maxPendingBytes - pendingBytes else { throw Failure.busy }
            guard DispatchTime.now() >= reconnectAfter else { throw Failure.unavailable }
            let current: LoomAssetWireTransport
            if let transport {
                current = transport
            } else {
                guard let created = makeTransport() else { throw Failure.unavailable }
                generation &+= 1
                if generation == 0 { generation = 1 }
                created.start { [weak self, weak created] in
                    if let created { self?.invalidate(created, retryDelay: 1) }
                }
                transport = created
                current = created
            }
            nextRequestId &+= 1
            if nextRequestId == 0 { nextRequestId = 1 }
            requests += 1
            pendingBytes += count
            return (current, generation, nextRequestId)
        }
    }

    private func invalidate(_ disconnected: LoomAssetWireTransport, retryDelay: TimeInterval) {
        guard !disconnected.recoversItself else { return }
        let shouldInvalidate = lock.withLock { () -> Bool in
            guard transport === disconnected else { return false }
            transport = nil
            reconnectAfter = .now() + retryDelay
            return true
        }
        if shouldInvalidate { disconnected.invalidate() }
    }

    private func release(_ count: Int) {
        lock.withLock {
            requests -= 1
            pendingBytes -= count
        }
    }

    private final class Reply {
        private let lock = NSLock()
        private let semaphore = DispatchSemaphore(value: 0)
        private var result: Result<LoomAssetDecodedOutput, Failure>?

        func resolve(_ outcome: Result<LoomAssetDecodedOutput, Failure>) {
            let resolved = lock.withLock { () -> Bool in
                guard result == nil else { return false }
                result = outcome
                return true
            }
            if resolved { semaphore.signal() }
        }

        func wait(until deadline: DispatchTime) -> Result<LoomAssetDecodedOutput, Failure>? {
            guard semaphore.wait(timeout: deadline) == .success else { return nil }
            return lock.withLock { result }
        }
    }
}

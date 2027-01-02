import Foundation
import LoomWireBytes

public struct LoomAssetEnvelope: Equatable {
    public typealias Operation = LoomAssetServiceInterface.Operation
    public typealias Status = LoomAssetServiceInterface.Status

    public enum Kind: UInt8, Equatable {
        case request = 1
        case reply = 2
    }

    public static let magic: UInt32 = 0x4c41_5331
    public static let currentVersion: UInt16 = 1
    public static let headerBytes = 36

    public let version: UInt16
    public let kind: Kind
    public let status: Status
    public let operation: Operation
    public let requestId: UInt64
    public let generation: UInt64
    public let body: Data

    public init?(version: UInt16 = LoomAssetEnvelope.currentVersion, kind: Kind, status: Status = .success,
                 operation: Operation, requestId: UInt64, generation: UInt64 = 1, body: Data) {
        guard version == Self.currentVersion, requestId > 0, generation > 0,
              Self.acceptsLength(body.count, kind: kind, status: status, operation: operation) else {
            return nil
        }
        self.version = version
        self.kind = kind
        self.status = status
        self.operation = operation
        self.requestId = requestId
        self.generation = generation
        self.body = body
    }

    public static func acceptsLength(_ length: Int, kind: Kind, status: Status, operation: Operation) -> Bool {
        guard length >= 0 else { return false }
        switch kind {
        case .request:
            return status == .success && (1...operation.maxInputBytes).contains(length)
        case .reply:
            if status == .success {
                return (1...operation.maxReplyBytes).contains(length)
            }
            return length == 0
        }
    }

    public func encode() -> Data {
        var data = Self.header(kind: kind, status: status, operation: operation, requestId: requestId,
                               generation: generation, bodyLength: body.count)
        data.append(body)
        return data
    }

    fileprivate static func header(kind: Kind, status: Status, operation: Operation, requestId: UInt64,
                                   generation: UInt64, bodyLength: Int) -> Data {
        var data = Data(capacity: headerBytes + bodyLength)
        LoomWireBytes.append(UInt32(bodyLength).byteSwapped, to: &data)
        LoomWireBytes.append(magic.byteSwapped, to: &data)
        LoomWireBytes.append(currentVersion.byteSwapped, to: &data)
        data.append(kind.rawValue)
        data.append(UInt8(status.rawValue))
        LoomWireBytes.append(UInt32(operation.rawValue).byteSwapped, to: &data)
        LoomWireBytes.append(requestId.byteSwapped, to: &data)
        LoomWireBytes.append(generation.byteSwapped, to: &data)
        LoomWireBytes.append(UInt32(0), to: &data)
        return data
    }

    package static func operation(in data: Data) -> Operation? {
        guard data.count >= headerBytes else { return nil }
        let code = LoomWireBytes.word(data, at: data.startIndex + 12, as: UInt32.self).byteSwapped
        return Operation(rawValue: Int32(bitPattern: code))
    }

    public static func decode(_ data: Data) -> LoomAssetEnvelope? {
        let start = data.startIndex
        guard let operation = operation(in: data),
              LoomWireBytes.word(data, at: start, as: UInt32.self).byteSwapped == data.count - headerBytes,
              LoomWireBytes.word(data, at: start + 4, as: UInt32.self).byteSwapped == magic,
              let kind = Kind(rawValue: data[start + 10]),
              let status = Status(rawValue: Int32(data[start + 11])),
              LoomWireBytes.word(data, at: start + 32, as: UInt32.self) == 0 else { return nil }
        return LoomAssetEnvelope(version: LoomWireBytes.word(data, at: start + 8, as: UInt16.self).byteSwapped,
                                 kind: kind, status: status, operation: operation,
                                 requestId: LoomWireBytes.word(data, at: start + 16, as: UInt64.self).byteSwapped,
                                 generation: LoomWireBytes.word(data, at: start + 24, as: UInt64.self).byteSwapped,
                                 body: data.dropFirst(headerBytes))
    }
}

public enum LoomAssetDecodedOutput: Equatable {
    case files([String: Data])
    case value(LoomAssetValue)
}

public enum LoomAssetWireResult: Equatable {
    case success(LoomAssetDecodedOutput)
    case status(LoomAssetServiceInterface.Status)
}

public enum LoomAssetWireMessage {
    public typealias Operation = LoomAssetServiceInterface.Operation
    public typealias Status = LoomAssetServiceInterface.Status

    public static func encodeRequest(_ input: Data, operation: Operation,
                                     requestId: UInt64 = 1, generation: UInt64 = 1) -> Data? {
        LoomAssetEnvelope(kind: .request, operation: operation, requestId: requestId, generation: generation, body: input)?.encode()
    }

    public static func encodeFilesReply(_ files: [String: Data], operation: Operation,
                                        requestId: UInt64 = 1, generation: UInt64 = 1) -> Data? {
        guard operation.valueLimits == nil, requestId > 0, generation > 0,
              let payloadSize = try? LoomAssetArchivePayload.checkedSize(files),
              LoomAssetEnvelope.acceptsLength(payloadSize, kind: .reply, status: .success, operation: operation) else {
            return nil
        }
        var data = LoomAssetEnvelope.header(kind: .reply, status: .success, operation: operation, requestId: requestId,
                                            generation: generation, bodyLength: payloadSize)
        LoomAssetArchivePayload.append(files, to: &data)
        return data
    }

    public static func encodeValueReply(_ value: LoomAssetValue, operation: Operation,
                                        requestId: UInt64 = 1, generation: UInt64 = 1) -> Data? {
        guard let limits = operation.valueLimits,
              acceptsDecodedValue(value, for: operation),
              let payload = try? LoomAssetValuePayload.encode(value, limits: limits) else {
            return nil
        }
        return LoomAssetEnvelope(kind: .reply, operation: operation, requestId: requestId, generation: generation, body: payload)?.encode()
    }

    public static func encodeFailureReply(_ status: Status, operation: Operation,
                                          requestId: UInt64 = 1, generation: UInt64 = 1) -> Data? {
        LoomAssetEnvelope(kind: .reply, status: status, operation: operation, requestId: requestId, generation: generation, body: Data())?.encode()
    }

    public static func decodeReply(_ data: Data, expectedOperation: Operation,
                                   requestId: UInt64 = 1, generation: UInt64 = 1) -> LoomAssetWireResult? {
        guard let header = LoomAssetEnvelope.decode(data),
              header.kind == .reply,
              header.requestId == requestId,
              header.generation == generation,
              header.operation == expectedOperation else {
            return nil
        }
        guard header.status == .success else {
            return .status(header.status)
        }
        if let limits = expectedOperation.valueLimits {
            guard let value = try? LoomAssetValuePayload.decode(header.body, limits: limits),
                  acceptsDecodedValue(value, for: expectedOperation) else {
                return nil
            }
            return .success(.value(value))
        }
        guard let files = try? LoomAssetArchivePayload.decode(header.body) else {
            return nil
        }
        return .success(.files(files))
    }

    private static func acceptsDecodedValue(_ value: LoomAssetValue, for operation: Operation) -> Bool {
        if operation.requiresRecord {
            guard case let .record(fields) = value else { return false }
            if operation == .localization {
                return fields.values.allSatisfy {
                    if case .string = $0 { return true }
                    return false
                }
            }
        }
        return true
    }
}

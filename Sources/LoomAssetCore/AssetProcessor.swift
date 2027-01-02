import CLoomBridge
import Foundation
import LoomAssetWire
import LoomBridge

public enum LoomAssetProcessor {
    public static func answer(_ data: Data) -> Data? {
        guard let operation = LoomAssetEnvelope.operation(in: data),
              data.count <= LoomAssetEnvelope.headerBytes + operation.maxInputBytes else { return nil }
        if operation != .installedPackage && operation != .localization {
            let bytes = [UInt8](data)
            return (try? loom_asset_answer(bytes, bytes.count).bytes()).map { Data($0) }
        }
        guard let request = LoomAssetEnvelope.decode(data), request.kind == .request else { return nil }
        let reply: Data? = autoreleasepool {
            if operation == .installedPackage {
                guard let files = try? LoomAssetArchiveParser.installedFiles(request.body) else { return nil }
                return LoomAssetWireMessage.encodeFilesReply(files, operation: operation, requestId: request.requestId, generation: request.generation)
            }
            guard let payload = try? localization(request.body) else { return nil }
            return LoomAssetEnvelope(kind: .reply, operation: operation, requestId: request.requestId,
                                     generation: request.generation, body: payload)?.encode()
        }
        return reply ?? LoomAssetWireMessage.encodeFailureReply(.malformed, operation: operation, requestId: request.requestId,
                                                                generation: request.generation)
    }

    package static func localization(_ input: Data) throws -> Data {
        let limits = LoomAssetValuePayload.Limits.storeRegistry
        guard !input.isEmpty, input.count <= limits.inputBytes,
              let strings = try PropertyListSerialization.propertyList(from: input, options: [], format: nil) as? [String: String],
              strings.count < limits.nodes else { throw LoomAssetValuePayload.Failure.malformed }
        return try LoomAssetValuePayload.encode(.record(strings.mapValues(LoomAssetValue.string)), limits: limits)
    }
}

#if !canImport(ObjectiveC)
private func autoreleasepool<Result>(invoking body: () throws -> Result) rethrows -> Result {
    try body()
}
#endif

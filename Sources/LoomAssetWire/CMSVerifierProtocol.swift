import Foundation
import LoomWireBytes

public enum LoomCMSVerifierInterface {
    public static let bundleName = "LoomCMSVerifier.xpc"
    public static let maxSignatureBytes = 32 << 10
    public static let maxCertificateBytes = 16 << 10
    public static let serviceTimeout: TimeInterval = 2
    public static let clientTimeout: TimeInterval = 3

    public static func acceptable(_ signature: Data, digest: Data, certificate: Data) -> Bool {
        !signature.isEmpty && signature.count <= maxSignatureBytes && digest.count == 32 &&
            !certificate.isEmpty && certificate.count <= maxCertificateBytes
    }
}

public struct LoomCMSSignerRecord: Equatable {
    public enum Algorithm: UInt8 {
        case rsaSHA256 = 1
        case ecdsaSHA256 = 2
    }

    public static let maxSignatureBytes = 1024
    public static let maxAttributeBytes = 4096
    private static let magic: [UInt8] = [0x43, 0x4d, 0x53, 0x31]

    public let algorithm: Algorithm
    public let signature: Data
    public let signedAttributes: Data?

    public init?(algorithm: Algorithm, signature: Data, signedAttributes: Data?) {
        guard (1...Self.maxSignatureBytes).contains(signature.count) else { return nil }
        if let signedAttributes {
            guard (2...Self.maxAttributeBytes).contains(signedAttributes.count), signedAttributes.first == 0x31 else { return nil }
        }
        self.algorithm = algorithm
        self.signature = Data(signature)
        self.signedAttributes = signedAttributes.map { Data($0) }
    }

    public var encoded: Data {
        var out = Data(Self.magic)
        out.append(algorithm.rawValue)
        Self.append(signature, to: &out)
        Self.append(signedAttributes ?? Data(), to: &out)
        return out
    }

    public static func decode(_ data: Data) -> LoomCMSSignerRecord? {
        let start = data.startIndex
        guard (9...9 + maxSignatureBytes + maxAttributeBytes).contains(data.count),
              data.starts(with: magic), let algorithm = Algorithm(rawValue: data[start + 4]) else { return nil }
        let signatureCount = Int(LoomWireBytes.word(data, at: start + 5, as: UInt16.self).byteSwapped)
        guard signatureCount <= data.count - 9 else { return nil }
        let attributesAt = start + 7 + signatureCount
        let attributesCount = Int(LoomWireBytes.word(data, at: attributesAt, as: UInt16.self).byteSwapped)
        guard attributesCount == data.endIndex - attributesAt - 2 else { return nil }
        return LoomCMSSignerRecord(algorithm: algorithm, signature: data[(start + 7)..<attributesAt],
                                   signedAttributes: attributesCount == 0 ? nil : data[(attributesAt + 2)...])
    }

    private static func append(_ field: Data, to out: inout Data) {
        LoomWireBytes.append(UInt16(field.count).byteSwapped, to: &out)
        out.append(field)
    }
}

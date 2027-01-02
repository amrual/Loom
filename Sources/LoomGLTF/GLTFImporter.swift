import CLoomBridge
import Foundation
import LoomBridge
import LoomModelPayload

public enum GLTFError: Error, Equatable {
    case notGLTF
    case malformed(String)
    case limitExceeded(String)
    case unsupported(String)
}

public struct GLTFImportOptions {
    public var limits: ModelPreviewLimits
    public var maxJSONDepth = 48

    public init(limits: ModelPreviewLimits) {
        self.limits = limits
    }

    public static let standard = GLTFImportOptions(limits: .standard)
    public static let plugin = GLTFImportOptions(limits: .plugin)
    public static let untrusted = GLTFImportOptions(limits: .untrusted)

    var words: [UInt64] {
        limits.words + [UInt64(clamping: min(maxJSONDepth, 128))]
    }
}

public enum GLTFImporter {
    public static func isGLB(_ data: Data) -> Bool {
        data.count >= 12 && data.prefix(4).elementsEqual([0x67, 0x6C, 0x54, 0x46])
    }

    public static func payload(from data: Data, options: GLTFImportOptions = .standard) throws -> Data {
        guard Int64(data.count) <= options.limits.maxFileSize else {
            throw GLTFError.limitExceeded("file is larger than \(options.limits.maxFileSize) bytes")
        }
        let words = options.words
        let answer = loom_gltf_read([UInt8](data), data.count, words, words.count)
        guard var bytes = try? answer.bytes(), let tag = bytes.popLast() else {
            throw GLTFError.malformed("model cannot be read")
        }
        switch tag {
        case 0: return Data(bytes)
        case 1: throw GLTFError.notGLTF
        case 2: throw GLTFError.malformed(String(decoding: bytes, as: UTF8.self))
        case 3: throw GLTFError.limitExceeded(String(decoding: bytes, as: UTF8.self))
        case 4: throw GLTFError.unsupported(String(decoding: bytes, as: UTF8.self))
        default: throw GLTFError.malformed("model cannot be read")
        }
    }
}

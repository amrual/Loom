import Foundation

public enum LoomAssetServiceInterface {
    public static let maxPendingBytes = 64 << 20
    public static let maxRequests = 8

    public enum Operation: Int32, CaseIterable {
        case archive = 1
        case installedPackage = 2
        case json = 3
        case widgetState = 4
        case storeRegistry = 5
        case storeBlob = 6
        case pluginMetadata = 7
        case localization = 8
        case widgetCallback = 9

        public var maxInputBytes: Int {
            valueLimits?.inputBytes ?? (self == .archive ? LoomAssetArchivePayload.maximumInputBytes : 32 << 20)
        }

        public var valueLimits: LoomAssetValuePayload.Limits? {
            switch self {
            case .archive, .installedPackage: return nil
            case .json: return .json
            case .pluginMetadata: return .pluginMetadata
            case .widgetState: return .widgetState
            case .widgetCallback: return .widgetCallback
            case .storeRegistry, .localization: return .storeRegistry
            case .storeBlob: return .storeBlob
            }
        }

        public var requiresRecord: Bool {
            switch self {
            case .widgetState, .widgetCallback, .storeBlob, .localization: return true
            case .archive, .installedPackage, .json, .storeRegistry, .pluginMetadata: return false
            }
        }

        public var maxReplyBytes: Int {
            valueLimits?.replyBytes ?? LoomAssetArchivePayload.maximumReplyBytes
        }

        public func replyBytes(forInput count: Int) -> Int {
            self == .storeBlob ? min(maxReplyBytes, 16 + count * 32) : maxReplyBytes
        }

        public var executionSeconds: TimeInterval { valueLimits == nil ? 10 : 2 }
        public var totalSeconds: TimeInterval { valueLimits == nil ? 15 : 3 }
    }

    public enum Status: Int32, CaseIterable {
        case success
        case malformed
        case unavailable
        case busy
    }
}

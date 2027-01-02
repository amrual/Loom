#if DEBUG
import CLoomBridge
import Dispatch
import Foundation
import LoomBridge

public final class DevInspectorServer {
    public typealias Handler = (DevInspectorRequest, @escaping (Data) -> Void) -> Void

    public let socketPath: String
    public let infoURL: URL
    public let token: String
    public var inputAllowed: () -> Bool = { false }

    private let handler: Handler
    private let queue = DispatchQueue(label: "loom.dev-inspector")
    private var handle: LoomBridgeObject?

    public init(socketPath: String, infoURL: URL, token: String = DevInspectorToken.generate(), handler: @escaping Handler) {
        self.socketPath = socketPath
        self.infoURL = infoURL
        self.token = token
        self.handler = handler
    }

    public func start() throws {
        guard handle == nil else { return }
        let open = Array(#"{"action":"inspectorOpen"}"#.utf8)
        let opened = try LoomBridgeObject(loom_cli_request(5, open, open.count))
        let reply = try LoomToolRequest.run("inspector", ["action": "start", "handle": opened.id, "socket": socketPath, "info": infoURL.path, "token": token])
        let body = (try? JSONSerialization.jsonObject(with: reply)) as? [String: Any]
        guard body?["ok"] as? Bool == true else {
            throw DevInspectorError(body?["code"] as? String ?? "posix", body?["message"] as? String ?? socketPath)
        }
        handle = opened
        let handler = self.handler
        queue.async { [weak self] in
            while let data = try? LoomToolRequest.run("inspector", ["action": "next", "handle": opened.id]),
                  let item = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
                  let requestID = (item["id"] as? NSNumber)?.uint64Value ?? (item["id"] as? Int).map(UInt64.init),
                  let name = item["cmd"] as? String,
                  let command = DevInspectorCommand(rawValue: name),
                  let needsInput = item["needsInput"] as? Bool {
                let request = DevInspectorRequest(command: command, args: item["args"] as? [String: Any] ?? [:])
                DispatchQueue.main.async { [weak self] in
                    guard let self else {
                        Self.sendReply(opened, requestID, DevInspectorResponse.failure(.malformed))
                        return
                    }
                    if needsInput && !self.inputAllowed() {
                        Self.sendReply(opened, requestID, DevInspectorResponse.failure(.inputDisabled))
                        return
                    }
                    handler(request) { response in
                        Self.sendReply(opened, requestID, response)
                    }
                }
            }
        }
    }

    public func stop() {
        guard let active = handle else { return }
        handle = nil
        _ = try? LoomToolRequest.run("inspector", ["action": "stop", "handle": active.id])
    }

    deinit {
        stop()
    }

    private static func sendReply(_ active: LoomBridgeObject, _ requestID: UInt64, _ data: Data) {
        DispatchQueue.global(qos: .userInitiated).async {
            var packet = (0 ..< 8).map { UInt8(truncatingIfNeeded: active.id >> ($0 * 8)) }
            packet.reserveCapacity(16 + data.count)
            packet.append(contentsOf: (0 ..< 8).map { UInt8(truncatingIfNeeded: requestID >> ($0 * 8)) })
            packet.append(contentsOf: data)
            _ = try? loom_cli_request(6, packet, packet.count).bytes()
        }
    }
}
#endif

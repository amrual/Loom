#if os(Linux) || os(Windows)
import CLoomHost
import Foundation

public enum HostText {
    private static let lock = NSLock()
    private static var found: String?

    public static func read(_ ask: (@escaping LoomTextFound) -> Void) -> String? {
        lock.withLock {
            found = nil
            ask { HostText.found = String(cString: $0) }
            return found
        }
    }
}
#endif

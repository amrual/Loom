import Foundation

public struct LoomHostRules {
    public var rowPadding: CGFloat = 0.25
    public var rowKeep: CGFloat?
    public var buildsRowsAheadLater = false
    public var rigidRows = false
    public var suppressesRowMotion = false
    public var fadesOffscreenMoves = false
    public var moveBackdrop: String?

    public init() {}
}

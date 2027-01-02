import LoomApp

public protocol LoomInteractionSnapshotSource: AnyObject {
    var interactionSnapshot: LoomPixelImage? { get }
}

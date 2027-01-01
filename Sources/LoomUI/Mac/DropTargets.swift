import AppKit
import LoomCore

public protocol LoomAppDragSource: NSDraggingSource {
    var appDragToken: String { get }
}

public extension NSPasteboard.PasteboardType {
    static let loomAppDrag = Self("org.loom.app-drag")
}

extension LoomDropContents {
    init(_ drag: NSDraggingInfo) {
        if let own = drag.draggingSource as? LoomAppDragSource { self.init(kinds: DropKinds.app, text: own.appDragToken); return }
        self.init(drag.draggingPasteboard)
    }

    init(_ board: NSPasteboard) {
        let types = Set(board.types ?? [])
        var files: [String] = []
        if types.contains(.fileURL), let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] {
            files = urls.map { $0.path }
        }
        if files.isEmpty, types.contains(LoomDropContents.filenames), let list = board.propertyList(forType: LoomDropContents.filenames) as? [String] {
            files = list
        }
        self.init(files: files, hasImage: types.contains(.tiff) || types.contains(.png),
                  text: types.contains(.string) ? board.string(forType: .string) ?? "" : nil, board: board.name.rawValue)
    }

    static let filenames = NSPasteboard.PasteboardType("NSFilenamesPboardType")
    static let types: [NSPasteboard.PasteboardType] = [.fileURL, filenames, .tiff, .png, .string, .loomAppDrag]

    static func types(_ kinds: UInt8) -> [NSPasteboard.PasteboardType] {
        var types: [NSPasteboard.PasteboardType] = []
        if kinds & DropKinds.files != 0 { types += [.fileURL, filenames] }
        if kinds & DropKinds.image != 0 { types += [.tiff, .png] }
        if kinds & DropKinds.text != 0 { types.append(.string) }
        if kinds & DropKinds.app != 0 { types.append(.loomAppDrag) }
        return types
    }
}

final class LoomDropShieldView: NSView {
    weak var owner: LoomView?
    var kinds: UInt8 = 0

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func isAccessibilityElement() -> Bool { false }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { owner?.draggingEntered(sender) ?? [] }
    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { owner?.draggingUpdated(sender) ?? [] }
    override func draggingExited(_ sender: NSDraggingInfo?) { owner?.draggingExited(sender) }
    override func draggingEnded(_ sender: NSDraggingInfo) { owner?.draggingEnded(sender) }
    override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { owner?.prepareForDragOperation(sender) ?? false }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool { owner?.performDragOperation(sender) ?? false }
}

extension LoomView {
    func syncDropShield() {
        guard let plan = rustPage?.shield(in: bounds) else {
            if let shield = dropShield {
                dropShield = nil
                shield.unregisterDraggedTypes()
                shield.removeFromSuperview()
            }
            return
        }
        let area = plan.area
        let shield: LoomDropShieldView
        if let existing = dropShield {
            shield = existing
        } else {
            shield = LoomDropShieldView(frame: area)
            shield.owner = self
            dropShield = shield
        }
        if shield.kinds != plan.kinds {
            shield.kinds = plan.kinds
            shield.unregisterDraggedTypes()
            shield.registerForDraggedTypes(LoomDropContents.types(plan.kinds))
        }
        if shield.frame != area { shield.frame = area }
        if shield.superview !== self || subviews.last !== shield { addSubview(shield, positioned: .above, relativeTo: nil) }
    }

    func registerDropTypesIfNeeded() {
        guard !dropRegistered else { return }
        dropRegistered = true
        registerForDraggedTypes(LoomDropContents.types)
    }

    public override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { dropEntered(sender) }
    public override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation { dropMoved(sender) }
    public override func draggingExited(_ sender: NSDraggingInfo?) { dropEnded() }
    public override func draggingEnded(_ sender: NSDraggingInfo) { dropEnded() }
    public override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { dropPrepared(sender) }
    public override func performDragOperation(_ sender: NSDraggingInfo) -> Bool { dropPerformed(sender) }
}

extension LoomView: LoomDropReceiver {
    static var dropCopy: NSDragOperation { .copy }
    var hasDropInput: Bool { documentTextInput != nil }

    private func point(of drag: NSDraggingInfo) -> CGPoint { convert(drag.draggingLocation, from: nil) }

    func pageDrop(_ contents: LoomDropContents, phase: String, drag: NSDraggingInfo?) -> Bool {
        rustPage?.drop(contents, phase: phase, at: drag.map { projectedPoint(fromView: point(of: $0)) } ?? .zero) ?? false
    }
    func dropContents(_ drag: NSDraggingInfo) -> LoomDropContents { LoomDropContents(drag) }
    func inputDropOperation(_ drag: NSDraggingInfo) -> NSDragOperation? { documentTextInput?.dragOperation(drag, at: point(of: drag)) }
    func performInputDrop(_ drag: NSDraggingInfo) -> Bool? { documentTextInput?.performDrop(drag, at: point(of: drag)) }
    func endInputDrop() { documentTextInput?.endDrag() }
}

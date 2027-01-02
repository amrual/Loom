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

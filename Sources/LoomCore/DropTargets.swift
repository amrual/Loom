import Foundation

public struct LoomDropContents: Equatable {
    public let kinds: UInt8
    public let files: [String]
    public let text: String
    public let board: String

    public init(kinds: UInt8, files: [String] = [], text: String = "", board: String = "") {
        self.kinds = kinds
        self.files = files
        self.text = text
        self.board = board
    }

    public init(files: [String], hasImage: Bool, text: String?, board: String) {
        var kinds: UInt8 = 0
        if !files.isEmpty { kinds |= DropKinds.files }
        if hasImage { kinds |= DropKinds.image }
        if text != nil { kinds |= DropKinds.text }
        self.init(kinds: kinds, files: files, text: text ?? "", board: board)
    }
}

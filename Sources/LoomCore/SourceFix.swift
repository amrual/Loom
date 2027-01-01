public struct LoomSourceFix: Equatable {
    public struct Edit: Equatable {
        public let offset: Int
        public let old: String
        public let new: String

        public init(offset: Int, old: String, new: String) {
            (self.offset, self.old, self.new) = (offset, old, new)
        }
    }

    public let edits: [Edit]

    public init(_ edits: [Edit]) { self.edits = edits }
}

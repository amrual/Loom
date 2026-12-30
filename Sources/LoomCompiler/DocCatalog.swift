import LoomCore

public enum LoomDocCatalog {
    public static let viewEntries = entries(.views, LoomCompletionData(libraries: []))
    static let modifierEntries = entries(.modifiers, LoomCompletionData(libraries: []))

    public static func extractPermission(from function: LoomFunction) -> String? {
        let library = LoomLibrary(name: "library", summary: "", functions: [function])
        return entries(.libraries, LoomCompletionData(libraries: [library])).first?.permission
    }

    private static func entries(_ filter: LoomBrowserFilter, _ data: LoomCompletionData) -> [LoomDocEntry] {
        LoomCompletion.browserSections(source: "", data: data, filter: filter).flatMap(\.items)
    }
}

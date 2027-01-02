import CLoomBridge
import LoomBridge
import Foundation

public enum LoomPlans {
    public static let split = load("SplitLayout")
    public static let navigation = load("NavigationLayout")
    public static let sections = load("SectionsLayout")
    public static let drawer = load("DrawerLayout")
    public static let modal = load("ModalLayout")
    public static let chrome = load("ChromeLayout")
    package static let codeEditor = load("CodeEditor")
    public static let morph = load("MorphLayout")
    public static let magnify = load("MagnifyLayout")
    package static let attributedText = load("AttributedText")
    package static let textPicture = load("TextPicture")
    public static let notice = load("Notice")

    private static func load(_ name: String) -> Document {
        let key = Array(name.utf8)
        guard let bytes = try? loom_page_compile_plan(UInt64(key.count), key, key.count).bytes(),
              let document = try? Document(data: Data(bytes), limits: .bundled) else {
            preconditionFailure("Missing bundled layout plan \(name)")
        }
        return document
    }
}

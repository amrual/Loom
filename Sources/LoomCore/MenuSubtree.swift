import Foundation

public enum LoomMenuSubtree {
    public static let minWidth: CGFloat = 100, clickMaxHeight: CGFloat = 600, hoverMaxHeight: CGFloat = 288
    public static let cornerRadius: CGFloat = 12, submenuAppearScale: CGFloat = 0.55

    package static func replaceSubmenu(_ list: inout [LoomMenuEntry], source: AnyObject, with entries: [LoomMenuEntry]) -> Bool {
        var found = false
        for index in list.indices {
            if list[index].source === source {
                list[index].submenu = entries
                found = true
            } else if !list[index].submenu.isEmpty, replaceSubmenu(&list[index].submenu, source: source, with: entries) {
                found = true
            }
        }
        return found
    }
}

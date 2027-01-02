import Foundation

enum FlatLevels {
    static func overlaps(_ a: CGRect, _ b: CGRect) -> Bool {
        !a.intersection(b).isEmpty
    }
}

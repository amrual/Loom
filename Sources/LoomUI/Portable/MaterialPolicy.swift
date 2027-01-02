import LoomCore

struct LoomMaterialKey: Hashable {
    let material: Int
    let dark: Bool
    let reduced: Bool
    var inactive = false
    var behindWindow = false

    var keepsWholeView: Bool { LoomMaterialTemplatePlan.keepsWholeView(inactive: inactive, behindWindow: behindWindow, isFull: LoomMaterialTemplates.isFull(material)) }

    func captured(hasBackdrop: Bool) -> LoomMaterialCapture? {
        if inactive { return .flatSublayers }
        guard hasBackdrop else { return keepsWholeView ? .firstSublayer : nil }
        return keepsWholeView ? .wholeGroup : .filteredBackdrop
    }
}

enum LoomMaterialCapture {
    case flatSublayers
    case firstSublayer
    case wholeGroup
    case filteredBackdrop
}

enum LoomMaterialTemplates {
    static let appearanceBasedRaw = LoomMaterialTemplatePlan.appearanceBasedRaw
    static let lightRaw = LoomMaterialTemplatePlan.lightRaw
    static let darkRaw = LoomMaterialTemplatePlan.darkRaw
    static let titlebarRaw = 3
    static let selectionRaw = 4
    static let menuRaw = 5
    static let popoverRaw = 6

    static func material(_ name: String) -> Int? {
        let hudWindowRaw: Int?
        if #available(macOS 10.14, *) { hudWindowRaw = 13 } else { hudWindowRaw = nil }
        return LoomMaterialTemplatePlan.materialRawValue(
            named: name,
            hudWindowRaw: hudWindowRaw,
            titlebarRaw: titlebarRaw,
            menuRaw: menuRaw,
            popoverRaw: popoverRaw,
            selectionRaw: selectionRaw
        )
    }

    static func isFull(_ material: Int) -> Bool { LoomMaterialTemplatePlan.isFull(material: material, menuRaw: menuRaw, selectionRaw: selectionRaw) }

    static func isInactiveWindow(isKey: Bool, isMain: Bool, appActive: Bool, canBecomeKey: Bool) -> Bool {
        !(isKey || (isMain && appActive) || !canBecomeKey)
    }
}

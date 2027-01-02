public enum LoomFieldStep {
    public static func takesLines(_ field: Element) -> Bool {
        field.kind == .textField && field.style.lineLimit >= 2 && !field.style.secure
    }
}

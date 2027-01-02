public enum LoomFocusedControlKey: Equatable {
    public static func consumesWhenBusy(_ name: String) -> Bool { name == "left" || name == "right" }
}

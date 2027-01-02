public enum LoomFrameRateMode: Equatable {
    case auto
    case native
    case fixed(Double)

    public init?(setting: String?) {
        guard let setting = setting?.lowercased() else { return nil }
        switch setting {
        case "auto": self = .auto
        case "native", "max": self = .native
        default:
            guard let rate = Double(setting), rate.isFinite, rate > 0 else { return nil }
            self = rate >= 120 ? .native : .fixed(rate)
        }
    }
}

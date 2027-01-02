public enum LoomSpellingScript: Hashable, Sendable, CaseIterable {
    case latin, greek, cyrillic, armenian, hebrew, arabic, devanagari, bengali, gurmukhi, gujarati, tamil, telugu, kannada, malayalam, sinhala, georgian, hangul

    public init?(_ letter: UInt16) {
        switch letter {
        case 0x41 ... 0x5A, 0x61 ... 0x7A, 0xAA, 0xBA, 0xC0 ... 0xD6, 0xD8 ... 0xF6, 0xF8 ... 0x2AF, 0x1E00 ... 0x1EFF, 0xFB00 ... 0xFB06: self = .latin
        case 0x370 ... 0x3FF, 0x1F00 ... 0x1FFF: self = .greek
        case 0x400 ... 0x52F, 0x1C80 ... 0x1C8F, 0x2DE0 ... 0x2DFF, 0xA640 ... 0xA69F: self = .cyrillic
        case 0x530 ... 0x58F: self = .armenian
        case 0x590 ... 0x5FF: self = .hebrew
        case 0x600 ... 0x6FF, 0x750 ... 0x77F, 0x8A0 ... 0x8FF, 0xFB50 ... 0xFDFF, 0xFE70 ... 0xFEFC: self = .arabic
        case 0x900 ... 0x97F: self = .devanagari
        case 0x980 ... 0x9FF: self = .bengali
        case 0xA00 ... 0xA7F: self = .gurmukhi
        case 0xA80 ... 0xAFF: self = .gujarati
        case 0xB80 ... 0xBFF: self = .tamil
        case 0xC00 ... 0xC7F: self = .telugu
        case 0xC80 ... 0xCFF: self = .kannada
        case 0xD00 ... 0xD7F: self = .malayalam
        case 0xD80 ... 0xDFF: self = .sinhala
        case 0x10A0 ... 0x10FF, 0x1C90 ... 0x1CBF: self = .georgian
        case 0x1100 ... 0x11FF, 0x3130 ... 0x318F, 0xAC00 ... 0xD7AF: self = .hangul
        default: return nil
        }
    }

    public init?(tag: String) {
        let parts = tag.lowercased().split { $0 == "-" || $0 == "_" }
        guard let language = parts.first else { return nil }
        if parts.contains("latn") || parts.contains("latin") {
            self = .latin
        } else if parts.contains("cyrl") {
            self = .cyrillic
        } else if parts.contains("arab") {
            self = .arabic
        } else if parts.contains("mong") {
            return nil
        } else {
            self.init(language: String(language))
        }
    }

    private init?(language: String) {
        switch language.lowercased() {
        case "el": self = .greek
        case "ru", "uk", "be", "bg", "mk", "sr", "kk", "ky", "tg", "tt", "mn", "ba", "cv", "os", "sah", "rue", "ce", "kv", "udm": self = .cyrillic
        case "hy": self = .armenian
        case "he", "iw", "yi": self = .hebrew
        case "ar", "fa", "ur", "ug", "ps", "ckb", "sd": self = .arabic
        case "hi", "mr", "ne", "sa", "bho", "mai": self = .devanagari
        case "bn", "as": self = .bengali
        case "pa": self = .gurmukhi
        case "gu": self = .gujarati
        case "ta": self = .tamil
        case "te": self = .telugu
        case "kn": self = .kannada
        case "ml": self = .malayalam
        case "si": self = .sinhala
        case "ka": self = .georgian
        case "ko": self = .hangul
        case "th", "lo", "km", "my", "bo", "ja", "zh": return nil
        default: self = .latin
        }
    }
}

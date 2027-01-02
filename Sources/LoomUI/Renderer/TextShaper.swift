import CLoomHost
import Foundation
import LoomCore

#if os(Linux) || os(Windows)
final class DesktopFonts: LoomFontSource {
    func register(_ file: URL) { loom_text_register(file.path) }

    func metrics(of face: LoomFontFace, size: CGFloat) -> LoomFontMetrics? { resolve(face.name, size: size)?.metrics }

    func resolve(_ name: String, size: CGFloat) -> (face: LoomFontFace, metrics: LoomFontMetrics)? {
        guard name != LoomFontFace.systemName else { return nil }
        let info = loom_text_registered(name)
        guard info.weight > 0 else { return nil }
        var face = LoomFontFace(name: name, weight: .init(number: Double(info.weight)))
        face.isItalic = info.italic
        let metrics = info.metrics
        return (face, .measured(size: size, ascender: CGFloat(metrics.ascent) * size, descender: -CGFloat(metrics.descent) * size,
                                capHeight: CGFloat(metrics.cap_height) * size, xHeight: CGFloat(metrics.x_height) * size))
    }
}
#endif

final class HostTextShaper {
    struct Cut: Hashable {
        let face: Face
        let italic: Bool
    }

    typealias Metrics = (ascent: Double, descent: Double)

    private var cuts: [Cut] = []
    private var metrics: [Metrics] = []
    private var indices: [Cut: Int] = [:]
    #if LOOM_CAPTURE
    var onRetainedParagraph: ((String) -> Void)?
    #endif

    init() { loom_paragraphs_open() }

    func index(_ cut: Cut) -> Int {
        if let index = indices[cut] { return index }
        let face = cut.face
        let made = loom_text_face(face.family, Float(face.size), Float(face.weight), Self.flags(cut), LoomFontFeatures.tags(of: face.features) ?? "")
        cuts.append(cut)
        metrics.append((Double(made.ascent), Double(made.descent)))
        indices[cut] = cuts.count - 1
        return cuts.count - 1
    }

    func metrics(_ face: Face) -> Metrics { metrics[index(Cut(face: face, italic: false))] }

    func style(_ face: Face, italic: Bool = false, kern: Double = 0) -> (cut: Cut, kern: Double) { (Cut(face: face, italic: italic), kern) }

    func mask(of text: String, _ face: Face, italic: Bool, scale: Float, x: Float) -> LoomTextMask? {
        let cut = Cut(face: face, italic: italic)
        let made = loom_label_mask(Self.plain(text), face.family, Float(face.size), Float(face.weight), Self.flags(cut), scale, x, 0, true,
                                   LoomFontFeatures.tags(of: face.features) ?? "")
        var bytes = [UInt8](repeating: 0, count: Int(made.width) * Int(made.height))
        guard !bytes.isEmpty, loom_label_mask_copy(&bytes, bytes.count) else { return nil }
        return LoomTextMask(x: Int(made.x), y: Int(made.y), width: Int(made.width), height: Int(made.height), bytes: bytes)
    }

    func width(of text: String, style: (cut: Cut, kern: Double)) -> Double {
        let face = style.cut.face
        let result = loom_paragraphs_shape(Self.plain(text), face.family, Float(face.size), Float(face.weight), Self.flags(style.cut), Float(style.kern),
                                           LoomFontFeatures.tags(of: face.features) ?? "")
        #if LOOM_CAPTURE
        if result.retained { onRetainedParagraph?(text) }
        #endif
        return result.width
    }

    func readingParts(of text: String) -> [LoomReadingPart] {
        (0..<loom_text_levels(Self.plain(text))).map { index in
            let part = loom_text_level(index)
            return LoomReadingPart(end: Int(part.end), level: Int(part.level), paragraph: Int(part.paragraph))
        }
    }

    static func plain(_ text: String) -> String { text.utf8.contains(0) ? String(decoding: text.utf8.map { $0 == 0 ? 0x20 : $0 }, as: UTF8.self) : text }

    private static func flags(_ cut: Cut) -> UInt32 { (cut.italic ? 1 : 0) | cut.face.flags }
}

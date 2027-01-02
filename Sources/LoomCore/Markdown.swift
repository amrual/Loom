import CLoomBridge; import Foundation

extension LoomRichMarkdown {
    package static let linksOnly = "links"
    package static let search: UInt64 = {
        if ("**\u{1ACF}" as NSString).range(of: "**").location != 0 { return UInt64(LOOM_MARKDOWN_UNICODE_17) }
        if ("**\u{0CC7}" as NSString).range(of: "**").location == 0 { return UInt64(LOOM_MARKDOWN_UNICODE_15) }
        return 0
    }()

    static func mayHoldMarkers(_ text: String, rich: Bool, bold: Bool = true) -> Bool {
        loom_markdown_rich(rich ? 2 : bold ? 3 : 4, text, text.utf8.count).reason == 1
    }

    @inline(__always) package static func appendLink(_ target: String, range: NSRange, to links: inout [(range: NSRange, target: String)], limit: Int = .max) {
        guard limit < 0 || (range.location >= 0 && range.length > 0 && range.length <= limit - range.location) else { return }
        if let last = links.last, last.range.upperBound == range.location, LoomText.identical(last.target, target) {
            links[links.count - 1].range.length += range.length
        } else {
            links.append((range, target))
        }
    }
}

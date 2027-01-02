import Foundation
import LoomCore

extension TextSystem {
    private static let knownFieldMetrics = LoomValueTable<LoomFont, (height: CGFloat, baseline: CGFloat)>(limit: 64)

    static func fieldMetrics(_ font: LoomFont) -> (height: CGFloat, baseline: CGFloat)? {
        knownFieldMetrics.value(font) { Thread.isMainThread ? LoomCoreTextBackend.singleLineFieldMetrics(font) : nil }
    }

    static func naturalSymbolSize(_ style: borrowing Style, font: FontSpec) -> CGSize? { LoomSymbolStyle.naturalSize(style, font: font) }
}

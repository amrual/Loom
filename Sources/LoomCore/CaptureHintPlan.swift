import Foundation

public struct LoomCaptureHintPlan: Equatable {
    public static let minimumWidth: CGFloat = 40

    public let frame: CGRect
    public let label: CGRect

    public init(text measured: CGSize, width: CGFloat, top: CGFloat) {
        let text = CGSize(width: measured.width.rounded(.up), height: measured.height.rounded(.up))
        let size = CGSize(width: min(width - 16, text.width + 24), height: text.height + 10)
        frame = CGRect(x: ((width - size.width) / 2).rounded(.down), y: top + 10, width: size.width, height: size.height)
        label = CGRect(x: ((size.width - text.width) / 2).rounded(.down), y: ((size.height - text.height) / 2).rounded(.down), width: text.width, height: text.height)
    }

    public static func canShow(text: String?, width: CGFloat) -> Bool { text?.isEmpty == false && width > minimumWidth }
}

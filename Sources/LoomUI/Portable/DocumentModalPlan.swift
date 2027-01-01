import Foundation
import LoomApp; import LoomCore
import LoomNavigation

public protocol LoomMorphCornerProviding: AnyObject {
    var morphCornerRadius: CGFloat { get }
    var morphCorners: LoomPlatformCorners { get }
}

public enum LoomDocumentModal {
    public typealias KeyResult = KeyHandlerResult

    public static var host = Host()
    public static let stackDidChange = Notification.Name("ModalStackDidChange")
    public static var layerDuration: Double?
    public static var presented: [PageEvents] {
        ModalSheet.live.filter { !$0.isClosing }.sorted { $0.owner < $1.owner }.compactMap { $0.page?.events }
    }

    public struct Bindings {
        public var responder: (() -> LoomPlatformResponder?)?
        public var any: (() -> KeyResult)?
        public var escape: (() -> KeyResult)?
        public var enter: (() -> KeyResult)?
        public var pointer: (() -> KeyResult)?
        public var closingPress: (() -> Void)?
    }

    public struct Region {
        public let view: LoomPlatformView
        public let rect: CGRect
        public let cornerRadius: CGFloat
        public let onHold: ((Bool) -> Void)?
        public let landingLayer: (() -> LoomPlatformLayer?)?

        public init(view: LoomPlatformView, rect: CGRect, cornerRadius: CGFloat = 0, onHold: ((Bool) -> Void)? = nil, landingLayer: (() -> LoomPlatformLayer?)? = nil) {
            self.view = view
            self.rect = rect
            self.cornerRadius = cornerRadius
            self.onHold = onHold
            self.landingLayer = landingLayer
        }

        public init(host: LoomHost, rect: CGRect, cornerRadius: CGFloat = 0, onHold: ((Bool) -> Void)? = nil, landing: (() -> LoomHostLayer?)? = nil) {
            self.init(view: host.appKitView ?? LoomPlatformView(), rect: rect, cornerRadius: cornerRadius, onHold: onHold, landingLayer: landing.map { layer in { layer()?.appKitLayer } })
        }
    }

    public struct MorphRequest {
        public var opening: Bool
        public var host: LoomPlatformView
        public var liveContent: LoomPlatformView
        public var restore: (LoomPlatformView) -> Void
        public var image: LoomPixelImage?
        public var background: LoomColor?
        public var borderWidth: CGFloat
        public var borderColor: LoomColor?
        public var cornerRadius: CGFloat
        public var controlCornerRadius: CGFloat
        public var controlCorners: LoomPlatformCorners
        public var control: CGRect
        public var modal: CGRect
        public var liveControl: (layer: LoomPlatformLayer, host: LoomPlatformView)?
        public var startingFrame: CGRect?
        public var completion: () -> Void
    }

    public struct Host {
        public var bind: ((LoomPlatformWindow, any LoomPageView, Bindings, PageEvents) -> Void)?
        public var unbind: ((LoomPlatformWindow, any LoomPageView) -> Void)?
        public var inset: (LoomPlatformWindow) -> CGFloat = { _ in 0 }
        public var presents: (PageEvents, LoomPlatformWindow) -> Bool = { _, _ in false }
        public var morph = LoomDocumentModal.engineMorph
        public var controlShape = { (view: LoomPlatformView) in LoomModalMorph.controlShape(view) }
        public var floatsAbove: (LoomPlatformView) -> Bool = { _ in false }
        public var arrowCursor = { LoomModalMorph.arrowCursor() }
        var prepare = LoomModalMorph.prepare

        public init() {}
    }

    public static func accessibilityChildren(of view: LoomPlatformView) -> [LoomPlatformView]? { view.window?.modals.accessible(in: view) }

    static let planner = LoomTokenPlan(LoomPlans.modal)

    public static func installLayoutTokens(_ tokens: [String: Int]) { planner.install(tokens) }
    public static var metrics: LoomRecord { planner.metrics }
    static func styled(_ name: String, _ arguments: [Value]) -> LoomRecord { planner.evaluate(name, arguments, styled: true) }

    public static func requested(_ size: CGSize) -> Value {
        .list([.double(size.width), .double(size.height)])
    }

    static func rectValue(_ rect: CGRect) -> Value {
        .list([.double(Double(rect.minX)), .double(Double(rect.minY)), .double(Double(rect.width)), .double(Double(rect.height))])
    }

    static func dimDuration(closing: Bool, animated: Bool) -> Value {
        (animated ? metrics[closing ? "dismiss" : "fade"] : nil) ?? .int(0)
    }

    static func offersMorph(_ view: LoomPlatformView, _ rect: @autoclosure () -> CGRect, in window: LoomPlatformWindow, held: Bool = false) -> Bool {
        view.window === window && (held || !view.isHiddenOrHasHiddenAncestor) && usable(rect())
    }
}

public protocol LoomDocumentModalMorphing: AnyObject {
    var isOpening: Bool { get }
    var presentedOpeningFrame: CGRect? { get }
    func retarget(to modal: CGRect, contentSize: CGSize)
    func cancel()
}

import AppKit
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

public extension NSScreen {
    var loomMaximumFramesPerSecond: Int {
        LoomFrameClock.benchRate ?? frameRate
    }
}

public extension WindowColorSpace {
    static func apply(to window: NSWindow) {
        if usesSRGB { window.colorSpace = .sRGB }
    }
}

public extension NSTextField {
    func setCursorToEnd() {
        let end = NSRange(location: stringValue.utf16.count, length: 0)
        textView?.setSelectedRange(end)
    }

    var textView: NSTextView? {
        let textView = window?.fieldEditor(true, for: self) as? NSTextView
        textView?.backgroundColor = .clear
        textView?.drawsBackground = true
        return textView
    }
}

extension LoomHapticKind {
    var feedbackPattern: NSHapticFeedbackManager.FeedbackPattern {
        switch self {
        case .generic: return .generic
        case .alignment: return .alignment
        case .levelChange: return .levelChange
        }
    }
}

extension LoomHapticTiming {
    var performanceTime: NSHapticFeedbackManager.PerformanceTime {
        switch self {
        case .now: return .now
        case .drawCompleted: return .drawCompleted
        }
    }
}

public final class LoomSystemHapticPerformer: LoomHapticPerformer {
    public func perform(_ kind: LoomHapticKind, timing: LoomHapticTiming) {
        NSHapticFeedbackManager.defaultPerformer.perform(kind.feedbackPattern, performanceTime: timing.performanceTime)
    }
}

public extension NSView {
    func snapshotBitmap(in region: CGRect) -> NSBitmapImageRep? {
        guard let rep = bitmapImageRepForCachingDisplay(in: region) else { return nil }
        cacheDisplay(in: region, to: rep)
        return rep
    }

    func snapshotPicture(in region: CGRect) -> CGImage? { snapshotBitmap(in: region)?.cgImage }

    var backingScaleFactor: CGFloat {
        window == nil ? System.backingScale : convertToBacking(CGSize(width: 1, height: 1)).width
    }

    var background: CGColor {
        get {
            if let view = self as? LoomBackgroundColorView {
                return view.backgroundColor
            }
            return layer?.backgroundColor ?? .white
        }
        set {
            if let view = self as? LoomBackgroundColorView {
                view.backgroundColor = newValue
            } else {
                layer?.backgroundColor = newValue
            }
        }
    }
}

extension NSView: GlassMountView {}

public final class AssistantContextAttachmentBox: NSObject {
    weak var provider: (any AssistantContextProviding)?

    init(_ provider: any AssistantContextProviding) {
        self.provider = provider
    }
}

private var assistantContextProviderAssociationKey: UInt8 = 0

public extension NSView {
    var assistantContextProvider: (any AssistantContextProviding)? {
        get {
            (objc_getAssociatedObject(self, &assistantContextProviderAssociationKey) as? AssistantContextAttachmentBox)?.provider
        }
        set {
            objc_setAssociatedObject(
                self,
                &assistantContextProviderAssociationKey,
                newValue.map(AssistantContextAttachmentBox.init),
                .OBJC_ASSOCIATION_RETAIN_NONATOMIC
            )
        }
    }
}

public extension AssistantDropTarget {
    var view: NSView? {
        get { host as? NSView }
        set { host = newValue }
    }

    var window: NSWindow? {
        get { hostWindow as? NSWindow }
        set { hostWindow = newValue }
    }
}

extension NSView: AssistantContextView {
    var contextParent: AssistantContextView? { superview }
    var contextChildren: [AssistantContextView] { subviews }
    var attachedContext: AssistantContextProviding? { assistantContextProvider }
    var controllerContext: AssistantContextProviding? { nextResponder as? AssistantContextProviding }

    var hidesContextText: Bool {
        if self is NSSecureTextField || (self as? NSTextField)?.cell is NSSecureTextFieldCell { return true }
        if let owner = (self as? NSTextView)?.delegate as? NSView, owner !== self, owner.hidesContextText { return true }
        return accessibilitySubrole() == .secureTextField
    }

    var contextText: String? {
        switch self {
        case let label as LoomAttributedText: return label.displayedText
        case let document as LoomView: return AssistantContextPolicy.sharedText(of: document.runtime, trust: document.trust)
        case let field as NSTextField: return field.stringValue
        case let input as NSTextView: return input.string
        default: return nil
        }
    }

    func contextView(atWindowPoint point: CGPoint) -> AssistantContextView? { hitTest((superview ?? self).convert(point, from: nil)) }
    func contextPoint(fromWindow point: CGPoint) -> CGPoint { convert(point, from: nil) }
    func contextBounds(in root: AssistantContextView) -> CGRect { convert(bounds, to: root as? NSView) }
}

extension NSWindow: AssistantContextWindow {
    var contextRoot: AssistantContextView? { contentView }
    var contextOwners: [AnyObject?] { [windowController, contentViewController] }
}

public enum AssistantContextResolver {
    public static var windowProviders: [(NSWindow, NSPoint) -> AssistantDropTarget?] = []

    public static func resolve(in window: NSWindow, atWindowPoint point: NSPoint) -> AssistantDropTarget? {
        if let target = AssistantContextPolicy.target(in: window, at: point) { return target }
        for provider in windowProviders {
            if let target = provider(window, point) { return target }
        }
        return nil
    }
}

public extension LoomScreenReport {
    static func visibleTexts(in root: NSView, skipping: [NSView] = [], limit: Int = 120) -> [String] {
        AssistantContextPolicy.visibleTexts(in: root, skipping: skipping, limit: limit)
    }
}

extension LoomView {
    @_spi(LoomTools) public func snapshotPNG(scale: CGFloat, drawsNativeControls: Bool = false) -> Data? {
        snapshotImage(scale: scale, drawsNativeControls: drawsNativeControls).flatMap { NSBitmapImageRep(cgImage: $0).representation(using: .png, properties: [:]) }
    }

    var snapshotControls: [NSView] {
        natives.values.map(\.view) + fields.values.map { $0 as NSView }
    }

    func snapshotControl(_ view: NSView, scale: CGFloat, flippedSpace: Bool) -> (LoomSnapshotCapture, CGImage)? {
        guard !view.isHiddenOrHasHiddenAncestor, view.isDescendant(of: self),
              let capture = LoomSnapshotCapture(bounds: view.bounds, visible: view.visibleRect.intersection(view.bounds),
                                                scale: scale, alpha: view.alphaValue,
                                                hostFlipped: isFlipped, spaceFlipped: flippedSpace, viewFlipped: view.isFlipped,
                                                convert: { view.convert($0, to: self) }),
              let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: capture.width, pixelsHigh: capture.height,
                                         bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                         colorSpaceName: .calibratedRGB, bytesPerRow: 0, bitsPerPixel: 0) else { return nil }
        rep.size = capture.source.size
        view.cacheDisplay(in: capture.source, to: rep)
        return rep.cgImage.map { (capture, $0) }
    }
}

extension LoomPageView {
    @_spi(LoomTools) public func automationKey(_ name: String) -> Bool {
        guard let chord = LoomKeyChord(name) else { return false }
        guard let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: NSEvent.ModifierFlags(rawValue: chord.modifiers.rawValue), timestamp: 0,
                                          windowNumber: window?.windowNumber ?? 0, context: nil, characters: chord.characters,
                                          charactersIgnoringModifiers: chord.characters, isARepeat: false, keyCode: chord.keyCode) else { return false }
        LoomDeveloperInput.performInternal { keyDown(with: event) }
        return true
    }
}

public extension LoomView {
    func interactionView(id: String, capturesSnapshot: Bool) -> NSView? {
        interactionProxy(id: id, capturesSnapshot: capturesSnapshot)
    }

    func hostedGlassView(id: String) -> NSView? { glassLayer(id: id)?.surface?.hostedGlass?.glass.view }
}

typealias LoomPressedGlass = GlassPressEntry<Element, CALayer, CATransform3D, NSView>

enum LoomNativeTextInk {
    static func value(_ color: LoomColor) -> Any { color.native }
}

extension LoomPageView {
    @_spi(LoomTools) public func snapshotPNG(scale: CGFloat) -> Data? {
        if let view = self as? LoomView { return view.snapshotPNG(scale: scale) }
        return snapshotImage(scale: scale).flatMap { NSBitmapImageRep(cgImage: $0).representation(using: .png, properties: [:]) }
    }
}

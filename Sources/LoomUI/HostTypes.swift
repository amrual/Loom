import Foundation
import LoomCore
@_exported import LoomCoreAnimationCA

public extension LoomPlatformView {
    @_spi(LoomTools) static var input: LoomInputHost = LoomAppKitInput()

    static var scrollInverted: () -> Bool = { System.isScrollInverted }
    static var isScrollInverted: Bool { scrollInverted() }
}

public extension LoomView {
    func layer(of element: Element) -> CALayer? { element.appKitLayer }

    internal static func fieldKeyName(_ key: String?, event: LoomInputEvent?) -> String? {
        key ?? event.flatMap { $0.keyCode == 53 ? "escape" : $0.shortcutName }
    }
}

public extension LoomPageView {
    func announceLayoutChange(focusingFirst: Bool = false) {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            guard focusingFirst else { return self.postLayoutChange() }
            guard self.window?.isVisible == true, let first = self.accessibilityChildren()?.first else { return }
            self.postLayoutChange(focusing: first)
        }
    }
}

public protocol LoomFocusProvider: LoomNativeTextInput, LoomFocusTargetProvider {}

extension LoomRasterSpace {
    static func of(_ window: LoomHostWindow?) -> CGColorSpace {
        guard let window else { return sRGB }
        return canonical(window.displayColorSpace)
    }
}

extension LoomShaderState {
    var displaySpace: CGColorSpace { LoomLayerWindow.displaySpace(of: owner) ?? LoomRasterSpace.sRGB }
}

public extension LoomHost {
    func shake(beep: Bool = true) {
        hostLayer?.shakeSideways()
        if beep { LoomModalMorph.beep() }
    }
}

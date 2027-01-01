import Foundation
import LoomCore

extension CALayer: InspectionOutlineLayer {}

extension LoomPlatformView {
    @_spi(LoomTools) public static func withSoftwareSnapshot<T>(_ body: () throws -> T) rethrows -> T {
        let glass = (LoomGlassTemplates.available, LoomGlassTemplates.cache)
        (LoomGlassTemplates.available, LoomGlassTemplates.cache) = (false, [:])
        defer {
            (LoomGlassTemplates.available, LoomGlassTemplates.cache) = glass
        }
        return try body()
    }
}

extension LoomView {
    func drawInspectionOutlines(_ groups: [RenderedInspection.Group]) {
        let host = content.sublayers?.first { $0.name == "loom.inspect" } ?? CALayer()
        if host.superlayer == nil {
            host.name = "loom.inspect"
            host.zPosition = 2000
            content.addSublayer(host)
        }
        LoomLayerTransaction.still {
            host.frame = content.bounds
            RenderedInspection.outline(groups, layers: host.sublayers ?? [], frame: renderedFrame) {
                let layer = CALayer()
                layer.borderWidth = 1
                host.addSublayer(layer)
                return layer
            }
        }
    }
}

extension LoomView {
    @_spi(LoomTools) public func automationSelect(_ element: Element, index: Int) -> Bool {
        guard AutomationActionPolicy.canSelect(isSegments: element.kind == .segments, disabled: element.style.disabled, busy: isBusy(element)) else { return false }
        pickSegment(element, index, changed: Double(index) != element.style.value)
        return true
    }
}

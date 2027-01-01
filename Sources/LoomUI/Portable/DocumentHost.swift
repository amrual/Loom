import Foundation
import LoomCore

public protocol LoomDocumentHost: AnyObject {
    var runtime: LoomRustSession { get }
    var bounds: CGRect { get }
    func updateNow()
}

public extension LoomDocumentHost {
    var trust: LoomTrust { runtime.trust }
}

public protocol LoomSecretFieldHost: LoomDocumentHost {
    func secretField(_ name: String) -> LoomSecretField
    func bindSecretField(_ name: String, _ field: LoomSecretField)
    func setSecretText(_ text: String?, for name: String)
}

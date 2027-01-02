import LoomBridge
import LoomCore

extension LoomMacPageView: LoomSecretFieldHost {
    package func secretField(_ name: String) -> LoomSecretField {
        if secretInputs[name] != nil { followSecretField(name) } else { bindSecretField(name, LoomSecretField()) }
        return secretInputs[name]?.field ?? LoomSecretField()
    }

    package func bindSecretField(_ name: String, _ field: LoomSecretField) {
        guard !name.isEmpty, secretInputs[name]?.field !== field else { return }
        secretInputs[name]?.field.follow(nil)
        secretInputs[name] = (field, LoomFieldSecretInput(read: { [weak self] in self?.typedSecret(name) ?? "" }, write: { [weak self] text in
            guard let self, session.handle?.observe([.string("secretField"), .string(name), .string(text)])?.firstFlag == true else { return }
            needsLayout = true
        }, submit: { [weak self] _ in
            guard let self, focusSecret(name) else { return }
            send([.int(11), .int(36), .null, .int(0)], editor: editing?.id)
        }))
        followSecretField(name)
    }

    private func focusSecret(_ name: String) -> Bool {
        guard var found = session.handle?.observe([.string("fieldOrder"), .string(name), .bool(true)]), let id = found.integer(8),
              send([.int(16), .int(Int(truncatingIfNeeded: id)), .int(0)]) else { return false }
        return window?.makeFirstResponder(self) != false
    }

    private func typedSecret(_ name: String) -> String? {
        var reply = session.handle?.observe([.string("secretField"), .string(name)])
        return reply?.text()
    }

    func followSecretFields() { secretInputs.keys.forEach(followSecretField) }

    private func followSecretField(_ name: String) {
        guard let bound = secretInputs[name] else { return }
        let hosted = slots.mounts.values.lazy.filter { $0.element.style.secretField == name }.compactMap { $0.element.renderObject as? LoomSecretInput }.first
        bound.field.follow(hosted ?? (typedSecret(name) == nil ? nil : bound.input)) { [weak self, weak hosted] in
            guard let self, let window else { return false }
            return hosted.map { window.makeFirstResponder($0.responder) } ?? focusSecret(name)
        }
    }
}

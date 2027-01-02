import LoomCore

public enum LoomBuiltinModules {
    public static let names = ["loom:vec3", "loom:vec2", "loom:flight", "loom:wind", "loom:chase", "loom:steer", "loom:weather"]

    public static var hostNames: [String] { LoomHostModules.names }

    public static var hostSource: String { LoomHostModules.source }

    public static func text(_ path: String) -> String? {
        if let host = LoomHostModules.text(path) { return host }
        guard names.contains(path) else { return nil }
        let bytes = LoomCompilerCall.answer(#"{"operation":"builtinModule"}"#, Array(path.utf8))
        return bytes.isEmpty ? nil : String(decoding: bytes, as: UTF8.self)
    }

    static func source(_ path: String) -> LoomModuleSource? {
        text(path).map { LoomModuleSource(id: path, text: $0) }
    }

    static let noFiles: LoomModuleResolver = { path, _ in
        throw CompileError(message: "module imports other than loom: modules require a resolver", line: 1, column: 1)
    }
}

import CLoomHost
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer

struct Prelude {
    final class Source {
        static let none = Source("")
        let text: String
        private(set) lazy var prepared = Result { try LoomCompiler.PreparedPrelude(text) }

        init(_ text: String) { self.text = text }
    }

    let source: Source
    var text: String { source.text }
    let libraries: LoomLibraries
    let nativeControls: Set<NodeKind>

    private static let lock = NSLock()
    private static var known: [URL: Prelude] = [:]

    private static func sources(_ folder: URL) -> [URL] {
        let files = try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)
        return (files ?? []).filter { $0.pathExtension == "loom" }.sorted { $0.lastPathComponent < $1.lastPathComponent }
    }

    static func cached(_ file: URL?) throws -> Prelude {
        guard let file else { return try Prelude(nil) }
        if let known = lock.withLock({ known[file] }) { return known }
        let made = try Prelude(file)
        lock.withLock { known[file] = made }
        return made
    }

    init(_ file: URL?) throws {
        guard let file else {
            source = .none
            libraries = .standard
            nativeControls = []
            return
        }
        let folder = file.deletingLastPathComponent()
        let core = try String(contentsOf: file, encoding: .utf8)
        for module in Self.sources(folder.appendingPathComponent("modules")) {
            LoomHostModules.register("telegram:" + module.deletingPathExtension().lastPathComponent, text: try String(contentsOf: module, encoding: .utf8))
        }
        let families = try Self.sources(folder.appendingPathComponent("families")).map {
            LoomPreludeBundle.Family(name: $0.deletingPathExtension().lastPathComponent, text: try String(contentsOf: $0, encoding: .utf8))
        }
        func read(_ name: String) throws -> Data? {
            let url = folder.appendingPathComponent(name)
            return FileManager.default.fileExists(atPath: url.path) ? try Data(contentsOf: url) : nil
        }
        let declarations = try read("TelegramLibraries.json"), contracts = try read("contracts.json")
        let whole = families.isEmpty || LoomPreludeBundle(core) != nil ? core
            : LoomPreludeBundle(core: core + "\n" + (try Self.forwarding(contracts)), families: families).text
        source = Source(Self.expand(whole))
        let withoutDialogs = try Self.registry(declarations)
        libraries = declarations == nil ? withoutDialogs : Self.withDialogs(withoutDialogs)
        nativeControls = declarations != nil ? [.textField] : []
    }

    private static func decode<T: Decodable>(_ data: Data, _ make: (Value) throws -> T) throws -> T {
        let value = LoomJSON.decodeUTF8(data, maxBytes: data.count, maxNodes: 2_000_000, maxDepth: 48, strict: true)
        if let made = value.flatMap({ try? make($0) }) { return made }
        return try JSONDecoder().decode(T.self, from: data)
    }

    private struct Contracts: Decodable {
        struct Link: Decodable {
            let base, variant, component: String?
            let map: [String: String]?
            let content: Bool?
            let parameters: [String]?

            init(_ value: Value) throws {
                let fields = try LoomRecordFields(value)
                base = try fields.optionalText("base")
                variant = try fields.optionalText("variant")
                component = try fields.optionalText("component")
                map = try fields.optional("map") { try LoomRecordFields($0).record.reduce(into: [:]) { $0[$1.key] = try LoomRecordFields.text($1.value) } }
                content = try fields.optional("content", LoomRecordFields.flag)
                parameters = try fields.optionalTexts("parameters")
            }
        }

        let contracts: [String: Link]

        init(_ value: Value) throws {
            contracts = try LoomRecordFields(LoomRecordFields(value)["contracts"]).record.reduce(into: [:]) { $0[$1.key] = try Link($1.value) }
        }
    }

    private static func forwarding(_ file: Data?) throws -> String {
        guard let file else { return "" }
        let links = try decode(file, Contracts.init).contracts
        func component(_ name: String) -> String { links[name]?.component ?? name }
        return links.sorted { $0.key < $1.key }.compactMap { name, link -> String? in
            guard let base = link.base, let parameters = link.parameters else { return nil }
            var arguments = parameters.map { parameter -> String in
                let key = String(parameter.prefix { !" =:".contains($0) })
                return "\(link.map?[key] ?? key): \(key)"
            }
            if let variant = link.variant { arguments.append("variant: .\(variant)") }
            let call = "\(component(base))(\(arguments.joined(separator: ", ")))" + (link.content == true ? " { content }" : "")
            return "component \(component(name))(\(parameters.joined(separator: ", "))) { \(call) }\n"
        }.joined()
    }

    private static func expand(_ text: String) -> String {
        let bytes = Array(text.utf8), brace = UInt8(ascii: "{")
        let marks = bytes.indices.dropLast().filter { bytes[$0] == brace && bytes[$0 + 1] == brace }
        guard !marks.isEmpty else { return text }
        let alphas = [0.6] + (0...32).map { i -> Double in
            let t = Double(i) / 32
            return 0.6 * (1 - t * t * t * (t * (t * 6 - 15) + 10))
        }
        let colors = "[" + alphas.map { "color(.background, opacity: \($0))" }.joined(separator: ", ") + "]"
        let stops = "[0.0, " + (0...32).map { String(0.4 + 0.6 * Double($0) / 32) }.joined(separator: ", ") + "]"
        let values = [("{{barFadeColors}}", colors), ("{{barFadeStops}}", stops)]
        var expanded = "", copied = 0
        for mark in marks {
            guard let (name, value) = values.first(where: { bytes[mark...].starts(with: $0.0.utf8) }) else { continue }
            expanded += String(decoding: bytes[copied..<mark], as: UTF8.self) + value
            copied = mark + name.utf8.count
        }
        return expanded + String(decoding: bytes[copied...], as: UTF8.self)
    }

    private struct Declaration: Decodable {
        struct Function: Decodable {
            let name, summary, kind, access: String
            let parameters, parameterTypes: [String]?
            let optional: Int?
            let returnType, sensitive: String?

            init(_ value: Value) throws {
                let fields = try LoomRecordFields(value)
                name = try fields.text("name")
                summary = try fields.text("summary")
                kind = try fields.text("kind")
                access = try fields.text("access")
                parameters = try fields.optionalTexts("parameters")
                parameterTypes = try fields.optionalTexts("parameterTypes")
                optional = try fields.optional("optional", LoomRecordFields.integer)
                returnType = try fields.optionalText("returnType")
                sensitive = try fields.optionalText("sensitive")
            }
        }

        let name, summary: String
        let scope, sensitive: String?
        let functions: [Function]

        init(_ value: Value) throws {
            let fields = try LoomRecordFields(value)
            name = try fields.text("name")
            summary = try fields.text("summary")
            scope = try fields.optionalText("scope")
            sensitive = try fields.optionalText("sensitive")
            functions = try fields.list("functions", Function.init)
        }
    }

    private static func sensitivity(_ name: String?) throws -> LoomSensitivity? {
        guard let name else { return nil }
        guard let known = LoomSensitivity(named: name) else { throw Failure("unknown sensitivity \(name)") }
        return known
    }

    private static func registry(_ file: Data?) throws -> LoomLibraries {
        guard let file else { return .standard }
        let declared = LoomLibraries()
        for library in LoomLibraries.standard.libraries.values { declared.declare(library) }
        for entry in try decode(file, { try LoomRecordFields.list($0, Declaration.init) }) where entry.scope != "host" {
            let prefix = entry.name + "."
            declared.declare(LoomLibrary(name: entry.name, summary: entry.summary, sensitive: try sensitivity(entry.sensitive), functions: try entry.functions.map { f in
                guard let kind = LoomFunction.Kind(named: f.kind), let access = LoomAccess(named: f.access) else { throw Failure("bad declaration \(f.name)") }
                return LoomFunction(f.name.hasPrefix(prefix) ? f.name : prefix + f.name, f.parameters ?? [], parameterTypes: f.parameterTypes ?? [],
                                    optional: f.optional ?? 0, kind: kind, access: access, returnType: f.returnType, sensitive: try sensitivity(f.sensitive), summary: f.summary)
            }))
        }
        let registry = LoomLibraries.standard.merged(with: declared)
        if registry.function("ui.pass", kind: .action) != nil {
            registry.implementAction("ui.pass") { _, call in (call.renderer as? Screen)?.passEvent() }
        }
        return registry
    }

    private static func withDialogs(_ libraries: LoomLibraries) -> LoomLibraries {
        let registry = LoomLibraries().merged(with: libraries)
        DocumentMenu.implement(in: registry)
        let targets: [(String, (Screen, String, Bool) -> Void)] = [
            ("ui.focus", { $0.wantFocus($1, selectAll: $2) }),
            ("ui.shake", { $0.wantShake($1, whole: false, silent: $2) }),
            ("ui.shakeWhole", { screen, id, _ in screen.wantShake(id, whole: true, silent: false) }),
        ]
        for (name, run) in targets where registry.function(name, kind: .action) != nil {
            registry.implementAction(name) { arguments, call in
                guard let id = arguments.first?.asString, let screen = call.renderer as? Screen else { return }
                run(screen, id, arguments.count > 1 && arguments[1].isTruthy)
            }
        }
        if registry.function("ui.unfocus", kind: .action) != nil {
            registry.implementAction("ui.unfocus") { _, call in (call.renderer as? Screen)?.endEditing() }
        }
        return registry
    }
}

extension DocumentMenu {
    @discardableResult
    static func show(_ items: [Value], from screen: Screen, picked: @escaping (Value?) -> Void) -> DocumentMenu? {
        let rows = items.map { item in
            let fields = item.fields ?? ["title": item]
            return Row(title: fields["title"]?.text ?? "", isEnabled: fields["enabled"]?.isTruthy ?? true, isHeader: fields["header"]?.isTruthy == true, isChecked: fields["checked"]?.isTruthy == true)
        }
        let point = screen.placement.apply(screen.menuPoint)
        let host = Desktop.window(of: screen)
        guard let view = host.stage?.view(of: screen) else { return nil }
        return show(rows, from: view, over: view, in: host, covering: CGRect(origin: point, size: .zero)) { row in picked(row.map { items[$0].fields?["id"] ?? .int($0) }) }
    }

    static func implement(in registry: LoomLibraries) {
        if registry.function("ui.menu", kind: .action) != nil {
            registry.implementAction("ui.menu") { arguments, call in
                guard let screen = call.renderer as? Screen, arguments.count > 1, let items = arguments[1].asList else { return }
                let options = arguments.count > 3 ? arguments[3].fields ?? [:] : [:]
                let menu = show(items, from: screen) { value in
                    if let value { call.send(arguments[0].text, [value]) }
                    if let close = options["close"]?.asString { call.send(close, []) }
                }
                if menu != nil, let open = options["open"]?.asString { call.send(open, []) }
            }
        }
        if registry.function("ui.menu", kind: .async) != nil {
            registry.implementAsync("ui.menu") { arguments, call in
                call.waiveTimeout()
                guard let screen = call.renderer as? Screen, let items = arguments.first?.asList else { return call.reply(.null) }
                if show(items, from: screen, picked: { call.reply($0 ?? .null) }) == nil { call.reply(.null) }
            }
        }
    }
}

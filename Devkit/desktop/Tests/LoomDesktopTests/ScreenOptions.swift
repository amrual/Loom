import Foundation
@testable import LoomDesktop
@testable import LoomRenderer
import protocol LoomUI.LoomModelAssetSource

@dynamicMemberLookup
struct Options {
    typealias Step = LoomDesktop.Options.Step

    fileprivate var window: LoomDesktop.Options
    let screen: URL
    private(set) var mock: URL?, prelude: URL?, theme: URL?
    private(set) var scenario: String?, screenThemeName: String?, explicitThemeName: String?
    private(set) var icons: URL?, media: URL?
    private(set) var background: String?, title: String?
    var models: LoomModelAssetSource?

    subscript<T>(dynamicMember path: WritableKeyPath<LoomDesktop.Options, T>) -> T {
        get { window[keyPath: path] }
        set { window[keyPath: path] = newValue }
    }

    subscript<T>(dynamicMember path: KeyPath<LoomDesktop.Options, T>) -> T { window[keyPath: path] }

    static func defaults(_ file: URL) throws -> [String: Defaults] {
        guard FileManager.default.fileExists(atPath: file.path) else { return [:] }
        return try JSONDecoder().decode([String: Defaults].self, from: Data(contentsOf: file))
    }

    func resolvedTheme(mockTheme: String?, systemIsDark: Bool = false) -> String {
        explicitThemeName ?? (mockTheme == "dark" ? "Night" : mockTheme == "light" ? "Day" : screenThemeName ?? (mockTheme == nil && systemIsDark ? "Night" : "Day"))
    }

    struct Defaults: Decodable {
        let title: String?, mock: String?, scenario: String?, theme: String?, background: String?
        let width: Double?, height: Double?
    }

    init(_ arguments: [String]) throws {
        var file: URL?, passed: [String] = [], rest = arguments[...]
        while let argument = rest.popFirst() {
            guard argument.hasPrefix("--") else {
                file = URL(fileURLWithPath: argument)
                continue
            }
            guard argument != "--verbose", let value = rest.popFirst() else {
                passed.append(argument)
                continue
            }
            switch argument {
            case "--mock": mock = URL(fileURLWithPath: value)
            case "--prelude": prelude = URL(fileURLWithPath: value)
            case "--scenario": scenario = value
            case "--theme":
                if let mark = value.range(of: ".json:", options: .caseInsensitive) {
                    theme = URL(fileURLWithPath: String(value[..<mark.upperBound].dropLast()))
                    explicitThemeName = String(value[mark.upperBound...])
                } else if value.lowercased().hasSuffix(".json") {
                    theme = URL(fileURLWithPath: value)
                } else {
                    explicitThemeName = value
                }
            case "--icons": icons = URL(fileURLWithPath: value)
            case "--media": media = URL(fileURLWithPath: value)
            default: passed += [argument, value]
            }
        }
        window = try LoomDesktop.Options(passed)
        guard let file else { throw Failure("no screen") }
        screen = file
        let folder = file.deletingLastPathComponent()
        func find(_ name: String) -> URL? {
            var base = folder
            for _ in 0..<4 {
                for file in [base.appendingPathComponent(name), base.appendingPathComponent("assets/" + name)] where FileManager.default.fileExists(atPath: file.path) { return file }
                base.deleteLastPathComponent()
            }
            return nil
        }
        let beside = file.deletingPathExtension().appendingPathExtension("mock.json")
        let shared = folder.appendingPathComponent("desktop.json")
        if let own = try Self.defaults(shared)[file.deletingPathExtension().lastPathComponent] {
            title = own.title
            if mock == nil {
                if let name = own.mock, scenario == nil { mock = folder.appendingPathComponent(name) }
                scenario = scenario ?? own.scenario
            }
            background = own.background
            if theme == nil, explicitThemeName == nil, let name = own.theme { screenThemeName = name }
            if window.size == nil, let width = own.width, let height = own.height { window.size = CGSize(width: width, height: height) }
        }
        for file in [beside, file.deletingPathExtension().appendingPathExtension("mock.loom")] where mock == nil && FileManager.default.fileExists(atPath: file.path) { mock = file }
        prelude = prelude ?? find("prelude/prelude.loom") ?? find("prelude.loom")
        theme = theme ?? find("theme/themes.json")
        icons = icons ?? find("icons") ?? find("icons.lvt")
        media = media ?? find("media/media.json")
    }
}

extension Desktop {
    static func run(_ screen: Screen, _ options: Options) throws -> Bool { try run(screen, options.window) }
}

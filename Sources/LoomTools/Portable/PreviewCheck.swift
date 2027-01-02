import Foundation
import LoomCore
@_spi(LoomTools) import LoomUI

public struct LoomPreviewSkin {
    public let prelude: String
    public let style: (LoomUIContext) -> LoomUIContext
    public init(prelude: String, style: @escaping (LoomUIContext) -> LoomUIContext) {
        self.prelude = prelude
        self.style = style
    }
}

public struct LoomPreviewCheck {
    public let rows: [[String: Any]]
    public let issues: [[String: Any]]
    public let milliseconds: Double

    public init(_ view: LoomChromePage, started: Double) {
        milliseconds = (ProcessInfo.processInfo.systemUptime - started) * 1000
        rows = view.inspectionRows()
        issues = LoomElementIndex(rows).validate(safeArea: view.bounds, dark: view.theme.isDark)
    }

    public static func compareSamples(_ samples: [(Document, (LoomTheme) -> LoomUIContext)], themes: [(name: String, theme: LoomTheme)]) throws -> [String: Any] {
        guard !themes.isEmpty, let (document, style) = samples.last else { throw LoomToolError("Missing sample or themes") }
        func open(_ document: Document, _ context: LoomUIContext) throws -> LoomDeveloperSession {
            var context = context
            context.sandboxHost = .studioPreview
            return try LoomDeveloperSession(document, context: context, registry: context.libraries, scenario: LoomScenario(), diagnostics: nil, recordCalls: false, trust: .user)
        }
        let reports = try themes.map { name, theme in
            try autoreleasepool {
                let frames = try samples.map { document, makeContext -> LoomPreviewCheck in
                    let context = makeContext(theme)
                    let start = ProcessInfo.processInfo.systemUptime
                    let session = try open(document, context)
                    return withExtendedLifetime(session) { LoomPreviewCheck(session.view, started: start) }
                }
                guard let candidate = frames.last else { throw LoomToolError("No candidate") }
                var result = candidate.compare(with: frames.dropLast().last)
                let context = style(theme)
                let budget = try LoomDeveloperSession.measureBudget(document) { try open(document, context) }
                result["budget"] = budget
                if budget["passed"] as? Bool != true { result["passed"] = false }
                result["theme"] = name
                return result
            }
        }
        return ["passed": reports.allSatisfy { $0["passed"] as? Bool == true }, "previews": reports]
    }

    public func compare(with prior: LoomPreviewCheck?, limit: Double = 500) -> [String: Any] {
        let bound: Any = limit.isFinite ? limit : (limit.isNaN ? "nan" : (limit > 0 ? "inf" : "-inf"))
        let request: [String: Any] = ["action": "compare", "priorIssues": prior?.issues ?? [], "issues": issues,
                                      "priorRows": prior?.rows ?? [], "rows": rows, "milliseconds": milliseconds, "limit": bound]
        guard let data = try? LoomToolRequest.run("sheet", request),
              let result = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return ["passed": false] }
        return result
    }
}

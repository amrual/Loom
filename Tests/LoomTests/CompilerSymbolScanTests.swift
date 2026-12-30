import XCTest
import LoomCore
@testable import LoomCompiler

final class CompilerSymbolScanTests: XCTestCase {

    func testHoverAndDefinitionFollowShadowedBindings() throws {
        let source = """
        state title: int = 1
        component Badge(title: string) {
            VStack {
                Text(title + "/before")
                VStack {
                    let title =
                        title + "/initializer"
                    Text(title + "/inside")
                }
                Text(title + "/after")
            }
        }
        VStack {
            Badge(title: "parameter")
            VStack {
                let title = title + 1
                Text(title)
            }
            Text(str(title))
        }
        """
        let text = source as NSString
        let data = LoomCompletionData()
        let identifierLength = "title".utf16.count
        let nestedDeclaration = "title =\n"
        for (reference, declaration, signature) in [
            (#"title + "/before""#, "title: string", "let title: string"),
            (#"title + "/initializer""#, "title: string", "let title: string"),
            (#"title + "/inside""#, nestedDeclaration, "let title"),
            (#"title + "/after""#, "title: string", "let title: string"),
            ("title + 1", "title: int", "state title: int"),
            ("title))", "title: int", "state title: int"),
        ] {
            let use = text.range(of: reference).location
            let definition = text.range(of: declaration).location
            let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: use + 1, data: data), reference)
            XCTAssertEqual(hover.range, NSRange(location: use, length: identifierLength), reference)
            XCTAssertEqual(hover.doc.signature, signature, reference)
            XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: definition, length: identifierLength)), reference)
        }
    }

    func testHoverInIncompleteInitializerUsesOuterBinding() throws {
        let source = """
        state title: int = 1
        VStack {
            let title = title +
            ¿
        """
        let text = source as NSString
        let reference = text.range(of: "title +").location
        let declaration = text.range(of: "title: int").location
        let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: reference + 1, data: LoomCompletionData()))
        XCTAssertEqual(hover.doc.signature, "state title: int")
        XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: declaration, length: "title".utf16.count)))
    }

    func testHoverIgnoresIdentifiersInComponentParameterDefaults() throws {
        let source = """
        state title: int = 1
        component Badge(label: int = max(0, title), suffix) {
            Text(str(title))
        }
        """
        let text = source as NSString
        let reference = text.range(of: "title))").location
        let declaration = text.range(of: "title: int").location
        let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: reference + 1, data: LoomCompletionData()))
        XCTAssertEqual(hover.doc.signature, "state title: int")
        XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: declaration, length: "title".utf16.count)))
    }

    func testHoverInTypeAnnotationUsesTypeWithSameNamedLocal() throws {
        let source = """
        type Row { title: string }
        enum Style { compact, regular }
        state row: Row?
        VStack {
            let Row = 1
            let Style = 2
            let value: Row? = row
            let style: Style? = nil
            Text(str(Row))
        }
        """
        let text = source as NSString
        let data = LoomCompletionData()
        for (name, signature) in [("Row", "type Row { title: string }"), ("Style", "enum Style { compact, regular }")] {
            let reference = text.range(of: "\(name)? =", options: .backwards).location
            let declaration = text.range(of: "\(name) {").location
            let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: reference + 1, data: data))
            XCTAssertEqual(hover.doc.signature, signature)
            XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: declaration, length: name.utf16.count)))
        }
        let valueReference = text.range(of: "Row))").location
        let localDeclaration = text.range(of: "Row =").location
        let valueHover = try XCTUnwrap(LoomCompletion.documentation(source, at: valueReference + 1, data: data))
        XCTAssertEqual(valueHover.doc.signature, "let Row")
        XCTAssertEqual(valueHover.doc.sourceLocation, .document(NSRange(location: localDeclaration, length: "Row".utf16.count)))
    }

    func testOneLineDeclarationsCompleteLikeWrappedOnes() {
        let data = LoomCompletionData()
        for (header, typed, expected) in [
            ("func toggle(id) {", "selected = contains(selected, id) ? filter(selected, x => x != id) : sel", "selected"),
            ("func money(n) {", #"return "€" + (floor(n) == n ? str(n) : fix"#, "fixed"),
            ("func width(wide: bool) -> int =", "wide ? 1 : ma", "max"),
            ("func size(n) =", #"["width": n, "height": ma"#, "max"),
            ("func route(from, to) =", #"from + " -> " + st"#, "str"),
            ("component Day(n, out) {", #"Text(out ? "" : str(n)).frame(width: ma"#, "max"),
            ("component Chosen {", "for id, i in compact ? [] : sel", "selected"),
            ("component Day(n) {", "let width: int = n > 9 ? 40 : ma", "max"),
            ("component Day(n) {", "let width: in", "int"),
            ("component Day(size: [string: int] =", #"["width": ma"#, "max"),
            ("component Day(n, tint =", "color(.text, opacity: ma", "max"),
        ] {
            func labels(_ separator: String) -> [String] {
                let source = "state selected = []\n" + header + separator + typed
                return LoomCompletion.complete(source, cursor: source.utf16.count, data: data).items.map(\.label)
            }
            XCTAssertTrue(labels(" ").contains(expected), header + " " + typed)
            XCTAssertEqual(labels(" "), labels("\n"), header + " " + typed)
        }
    }

    func testHoverFollowsActionVarAfterInitializer() throws {
        let source = """
        state total: int = 1
        on increment() {
            var total = total + 1
            emit("changed", total)
        }
        """
        let text = source as NSString
        let data = LoomCompletionData()
        for (reference, declaration) in [("total +", "total: int"), ("total)", "total =")] {
            let use = text.range(of: reference).location
            let definition = text.range(of: declaration).location
            let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: use + 1, data: data))
            XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: definition, length: "total".utf16.count)))
        }
    }

    func testHoverFollowsFunctionParametersIntoAnExpressionBody() throws {
        let source = """
        state width: int = 1
        func area(width: int, height: int) = width * height
        func scaled(height: int) -> int = height * width
        Text(str(width))
        """
        let text = source as NSString
        let data = LoomCompletionData()
        for (reference, declaration, signature) in [
            ("width * height", "width: int, height", "let width: int"),
            ("height\nfunc", "height: int) = width", "let height: int"),
            ("height * width", "height: int) ->", "let height: int"),
            ("width\nText", "width: int = 1", "state width: int"),
            ("width))", "width: int = 1", "state width: int"),
        ] {
            let use = text.range(of: reference).location
            let definition = text.range(of: declaration).location
            let hover = try XCTUnwrap(LoomCompletion.documentation(source, at: use + 1, data: data), reference)
            XCTAssertEqual(hover.doc.signature, signature, reference)
            XCTAssertEqual(hover.doc.sourceLocation, .document(NSRange(location: definition, length: hover.range.length)), reference)
        }
    }

    func testFunctionParametersAreOfferedWhileTheExpressionIsTyped() {
        let data = LoomCompletionData()
        let typed = [
            ("", "width"), ("wid", "width"), ("width * ", "height"), ("width * hei", "height"), ("max(width, ", "height"), ("shop.cart.size(width, ", "height"),
            ("[width, hei", "height"), ("\"\\(wid", "width"), ("map(range(width), row => row * hei", "height"), ("width > 8 ? width : hei", "height"),
            ("/* 🗺️ */ \"area: \\(hei", "height"),
        ]
        for header in ["func area(width, height) = ", "func area(width, height) =\n    ", "func area(width, height) -> [string: int]? = "] {
            for (code, parameter) in typed {
                for rest in ["", "\n\nfunc twice(value) = value * 2\nText(str(twice(4)))"] {
                    let start = "import shop\n" + header + code
                    let items = LoomCompletion.complete(start + rest, cursor: start.utf16.count, data: data).items
                    XCTAssertEqual(items.first { $0.label == parameter }?.signature, "let \(parameter)", start + rest)
                }
            }
        }
    }

    func testPreludeEntriesScanTypedAndNestedDefaultParameters() {
        let source = """
        component Empty {
            Spacer()
        }

        component Card(
            title: string,
            counts: [string: int] = ["a": 1, "b": (2 + 3)],
            tags: [string]? = [fmt("x", "y"), "z"],
            flag: bool = false
        ) {
            VStack {
                Text(title)
                Text("1")
                Text("2")
                Text("3")
                Text("4")
                Text("5")
                Text("6")
                Text("7")
                Text("8")
                Text("9")
                Text("10")
                Text("11")
            }
        }
        """
        let entries = LoomCompletion.browserSections(source: "", data: LoomCompletionData(prelude: source), filter: .prelude).flatMap(\.items)
        XCTAssertEqual(entries.map(\.name), ["Empty", "Card"])
        XCTAssertTrue(entries[0].parameters.isEmpty)
        XCTAssertEqual(entries[0].signature, "Empty()")
        XCTAssertEqual(entries[0].insertTemplate, "Empty()")

        let params = entries[1].parameters
        XCTAssertEqual(params.count, 4)
        XCTAssertEqual(params[0].name, "title")
        XCTAssertEqual(params[0].type, "string")
        XCTAssertNil(params[0].defaultValue)
        XCTAssertFalse(params[0].optional)

        XCTAssertEqual(params[1].name, "counts")
        XCTAssertEqual(params[1].type, "[string: int]")
        XCTAssertEqual(params[1].defaultValue, "[\"a\": 1, \"b\": (2 + 3)]")
        XCTAssertTrue(params[1].optional)

        XCTAssertEqual(params[2].name, "tags")
        XCTAssertEqual(params[2].type, "[string]?")
        XCTAssertEqual(params[2].defaultValue, "[fmt(\"x\", \"y\"), \"z\"]")
        XCTAssertTrue(params[2].optional)

        XCTAssertEqual(params[3].name, "flag")
        XCTAssertEqual(params[3].type, "bool")
        XCTAssertEqual(params[3].defaultValue, "false")
        XCTAssertTrue(params[3].optional)

        if case let .prelude(symbol, _, snippet)? = entries[1].sourceLocation {
            XCTAssertEqual(symbol, "Card")
            XCTAssertTrue(snippet.hasSuffix("\n    …"))
        } else {
            XCTFail("expected prelude sourceLocation")
        }
    }

    func testFunctionBodiesCompleteLikeEventHandlers() {
        let data = LoomCompletionData()
        func labels(in declaration: String, typing text: String) -> [String] {
            let start = "import scroll\nimport time\nstate unread = 3\n\(declaration) {\n    unread = 0\n    \(text)"
            let source = start + "\n}\nVStack { Text(str(unread)) }"
            return LoomCompletion.complete(source, cursor: start.utf16.count, data: data).items.map(\.label).filter { $0 != "jumpToBottom" }
        }
        let handler = "on jumpToBottom()"
        XCTAssertEqual(labels(in: handler, typing: "scroll.to"), ["to", "toOffset"])
        XCTAssertEqual(labels(in: handler, typing: "await time."), ["sleep"])
        let statements = Set(labels(in: handler, typing: ""))
        XCTAssertTrue(statements.isSuperset(of: ["unread", "scroll", "after", "emit", "withAnimation", "return", "if", "for"]))
        XCTAssertTrue(statements.isDisjoint(with: ["VStack", "component", "state", "import"]))
        for declaration in ["func jumpToBottom()", "func jumpToBottom() -> bool", "async func jumpToBottom()"] {
            for text in ["", "e", "scroll.", "scroll.to", "unread.", "await ", "await time.", "if unread > 0 { scroll."] {
                XCTAssertEqual(labels(in: declaration, typing: text), labels(in: handler, typing: text), "\(declaration) { \(text)")
            }
        }
    }

    func testActionsSuggestFunctionsAndConstantsOfModules() {
        let modules: LoomModuleResolver = { path, _ in
            LoomModuleSource(id: path, text: "component Tile { Text(1) }\nlet longest = 3\nfunc shorten(text) = slice(text, 0, longest)")
        }
        var data = LoomCompletionData()
        data.moduleResolver = modules
        for declaration in ["on rename(text)", "func rename(text)"] {
            let start = "import kit from \"./kit.loom\"\nimport \"./parts.loom\"\nstate title = \"\"\n\(declaration) {\n    title = "
            let source = start + "shorten(text) + kit.shorten(text) + str(longest)\n}\nText(title)"
            XCTAssertNoThrow(try LoomCompiler.compile(source, modules: modules), declaration)
            let labels = Set(LoomCompletion.complete(source, cursor: start.utf16.count, data: data).items.map(\.label))
            XCTAssertTrue(labels.isSuperset(of: ["kit", "shorten", "longest"]), declaration)
            XCTAssertFalse(labels.contains("Tile"), declaration)
        }
    }

    func testIncrementalCompletionResultsMatchFreshSymbolScans() {
        let cached = LoomCompletionData()
        let markedSources = [
            "state value: string = \"👩🏽‍💻\"\r\nVStack {\r\n    let pending = value\r\n    Text(§pen)\r\n}",
            "state value: string = \"👩🏽‍💻\"\r\nVStack {\r\n    let pending = value\r\n    Text(pe§n)\r\n}",
            "state value: string = \"👩🏽‍💻\"\r\nVStack {\r\n    let queued = value\r\n    Text(qu§e)\r\n}",
            "state value: string = \"👩🏽‍💻\"\r\nVStack {\r\n    let queued = value\r\n}\r\nText(qu§e)",
            "state value: string = \"👩🏽‍💻\"\r\nVStack {\r\n    let queued = value\r\n\r\nText(qu§e)"
        ]
        for markedSource in markedSources {
            let cursor = (markedSource as NSString).range(of: "§").location
            let source = markedSource.replacingOccurrences(of: "§", with: "")
            let fresh = LoomCompletion.complete(source, cursor: cursor, data: LoomCompletionData())
            let updated = LoomCompletion.complete(source, cursor: cursor, data: cached)
            XCTAssertEqual(updated.range, fresh.range)
            XCTAssertEqual(updated.items, fresh.items)
        }
    }

    func testTypedMemberResultsStayInSyncWithTheSourceAndPrefix() {
        let cached = LoomCompletionData()
        let base = """
        type Address { postalCode: string, phone: string, region: string }
        type Customer { address: Address }
        state customer: Customer = ["address": ["postalCode": "A", "phone": "B", "region": "C"]]
        Text(customer.address.
        """
        for (start, end) in [(base, ")"), (base, ""), (base.replacingOccurrences(of: "postalCode", with: "postcode"), ")"),
                             (base.replacingOccurrences(of: "customer.address", with: "customer[\"address\"]"), ")")] {
            for prefix in ["", "p", "po", "pos", "p", "r"] {
                let source = start + prefix + end
                let cursor = (start + prefix).utf16.count
                let reference = LoomCompletion.complete(source, cursor: cursor, data: LoomCompletionData())
                let actual = LoomCompletion.complete(source, cursor: cursor, data: cached)
                XCTAssertEqual(actual.range, reference.range)
                XCTAssertEqual(actual.items, reference.items)
                XCTAssertEqual(actual.items.first?.kind, .field)
            }
        }
    }

    func testMemberCompletionKeepsBuiltinDatesWhenOnlyAnnotationsEnableTypeChecking() {
        let data = LoomCompletionData()
        for declaration in ["state seed: int = 0", "let seed: int = 0", "var seed: int = 0",
                            "func read(d: date) = d", "func one() -> int = 1", "func identity<T>(a) = a"] {
            let prefix = declaration + "\nText(dateParse(\"type\").se"
            for suffix in [")", "", ")\nText(\""] {
                let result = LoomCompletion.complete(prefix + suffix, cursor: prefix.utf16.count, data: data)
                XCTAssertEqual(result.items.map(\.label), ["seconds"], declaration)
            }
        }
    }

    func testHoverAndLibraryBrowserListEnumCasesWithoutTheirPayloadTypes() {
        let source = """
        type Ticket { title: string }
        enum Selection { empty, ticket(Ticket) }
        state selection: Selection = Selection.Ticket
        """
        let text = source as NSString
        let data = LoomCompletionData()
        let summary = "Document enum with cases: empty, ticket."
        let name = text.range(of: "Selection =").location
        XCTAssertEqual(LoomCompletion.documentation(source, at: name, data: data)?.doc.summary, summary)
        let browser = LoomCompletion.browserSections(source: source, data: data).flatMap(\.items)
        XCTAssertEqual(browser.first { $0.name == "Selection" }?.summary, summary)
        let payloadType = NSMaxRange(text.range(of: "Selection.Ticket")) - 1
        XCTAssertNotEqual(LoomCompletion.documentation(source, at: payloadType, data: data)?.doc.kind, .enumCase)
    }

    func testTypedMemberCompletionResolvesAnImportAgainForEachRequest() {
        let start = """
        import parts from "./parts.loom"
        type Item { label: string }
        type Wrapper { item: Item }
        state box: Wrapper = ["item": ["label": "Value"]]
        Text(box.item.
        """
        func labels() -> [String] {
            LoomCompletion.complete(start + "l)", cursor: start.utf16.count + 1, data: data).items.map(\.label)
        }
        var data = LoomCompletionData()
        var module = "component Tile { Text(1) }"
        data.moduleResolver = { path, _ in LoomModuleSource(id: path, text: module) }
        XCTAssertEqual(labels(), ["label"])
        module = "component Tile {"
        XCTAssertFalse(labels().contains("label"))
    }

    func testModuleSuggestionsRespectTheFirstImportAndStopAtLexicalErrors() {
        var data = LoomCompletionData()
        var name = "First"
        data.moduleResolver = { path, _ in
            let component = path == "./one.loom" ? name : "Second"
            return LoomModuleSource(id: path, text: "component \(component) { Text(1) }")
        }
        let line = "import parts from \"./one.loom\"\r\n"
        let next = "import parts from \"./two.loom\"\r\n"
        func labels(_ imports: String) -> [String] {
            let text = imports + "parts."
            return LoomCompletion.complete(text, cursor: text.utf16.count, data: data).items.map(\.label)
        }
        XCTAssertEqual(labels(line + next), ["First"])
        name = "Revised"
        XCTAssertEqual(labels(line + next), ["Revised"])
        XCTAssertEqual(labels(line + "¿\r\n" + next), ["Revised"])
        XCTAssertFalse(labels("¿\r\n" + next).contains("Second"))
        XCTAssertEqual(labels(next), ["Second"])
    }

    func testModuleHelpUsesTheEditedPathAndOnlyCompleteImports() throws {
        let prefix = String(repeating: " ", count: 300) + "\n"
        var data = LoomCompletionData()
        data.moduleResolver = { path, _ in
            let field = path == "./one.loom" ? "first" : "second"
            return LoomModuleSource(id: path, text: "func captionFor(\(field): string) -> string = \(field)")
        }
        for (path, field) in [("one", "first"), ("two", "second")] {
            let code = prefix + "import \"./\(path).loom\"\nText(captionFor("
            let cursor = code.utf16.count
            let help = try XCTUnwrap(LoomCompletion.signatureHelp(code, cursor: cursor, data: data))
            XCTAssertEqual(help.parameters.first?.name, field)
            XCTAssertEqual(LoomCompletion.documentation(code, at: cursor - 2, data: data)?.doc, help.doc)
        }
        var field = "first", reads = 0
        data.moduleResolver = { path, _ in
            reads += 1
            return LoomModuleSource(id: path, text: "func captionFor(\(field): string) -> string = \(field)")
        }
        let code = "import \"./one.loom\"\nText(captionFor(", cursor = code.utf16.count
        for name in ["first", "second", "third"] {
            field = name
            let before = reads
            XCTAssertEqual(LoomCompletion.signatureHelp(code, cursor: cursor, data: data)?.parameters.map(\.name), [name])
            XCTAssertGreaterThan(reads, before)
            XCTAssertEqual(LoomCompletion.documentation(code, at: cursor - 2, data: data)?.doc.parameters.map(\.name), [name])
        }
        let broken = prefix + "¿\nimport \"./two.loom\"\nText(captionFor("
        XCTAssertNil(LoomCompletion.signatureHelp(broken, cursor: broken.utf16.count, data: data))
        XCTAssertNil(LoomCompletion.documentation(broken, at: broken.utf16.count - 2, data: data))
    }

    func testSyntaxTokensPreserveValidMultilinePrefixWhenALaterLineHasAnError() {
        let source = #"""
        VStack {
          Text("""
            Café 👩🏽‍💻
                 preserved indent
          """)
          Text(¿)
          // End-of-line comment
          Text("Later")
        }
        """#
        let literal = #"""
        """
            Café 👩🏽‍💻
                 preserved indent
          """
        """#
        for input in [source, source.replacingOccurrences(of: "¿", with: #""OK""#)] {
            for ending in ["\n", "\r\n"] {
                let text = input.replacingOccurrences(of: "\n", with: ending)
                let ns = text as NSString
                let tokens = LoomSyntax.tokens(text)
                let expectedLiteral = ns.range(of: literal.replacingOccurrences(of: "\n", with: ending))
                XCTAssertTrue(tokens.contains { $0.kind == .string && $0.range == expectedLiteral })
                XCTAssertTrue(tokens.contains { $0.kind == .comment && $0.range == ns.range(of: "// End-of-line comment") })
                XCTAssertTrue(tokens.contains { $0.kind == .string && $0.range == ns.range(of: #""Later""#) })
            }
        }
    }
}

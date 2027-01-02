public struct LoomTestReport: Codable {
    public struct Result: Codable {
        public let file: String
        public let name: String
        public let scenario: String?
        public let line: Int
        public let error: String?
        /// What the Rust runner says about the test beside its result.
        public var notes: [String]? = nil
        public var passed: Bool { error == nil }
    }

    public let tests: [Result]
    public let passed: Int
    public let failed: Int

    public var summary: String {
        let failures = tests.compactMap { test in test.error.map { "\(test.file):\(test.line) \(test.name): \($0)" } }
        return (["\(passed) passed, \(failed) failed"] + failures).joined(separator: "\n")
    }
}

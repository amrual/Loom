import Foundation

package enum WindowsShare {
    package static func standardize(_ path: String) -> String? {
        guard var reader = loomPageAsk([.string("windowsShare"), .string("standardize"), .string(path)]),
              reader.byte() == 1 else { return nil }
        return reader.text()
    }

    package static func resolve(_ path: String, to target: String, network: String) -> String {
        var reader = loomPageAsk([.string("windowsShare"), .string("resolve"), .string(path), .string(target), .string(network)])
        return reader?.text() ?? target
    }
}

package extension URL {
    var standardizedFile: URL {
        #if os(Windows)
        if let share = WindowsShare.standardize(path) { return URL(fileURLWithPath: share, isDirectory: hasDirectoryPath) }
        #endif
        return standardizedFileURL
    }

    var resolvedFile: URL { standardizedFile.linkedFile }

    var linkedFile: URL {
        let target = resolvingSymlinksInPath()
        #if os(Windows)
        let network = URL(fileURLWithPath: "UNC", isDirectory: true).path
        return URL(fileURLWithPath: WindowsShare.resolve(path, to: target.path, network: network), isDirectory: hasDirectoryPath)
        #else
        return target
        #endif
    }
}

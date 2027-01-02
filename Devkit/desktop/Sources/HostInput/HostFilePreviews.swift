#if (os(Linux) || os(Windows)) && LOOM_PLATFORM_SERVICES
import CLoomHost
import Foundation
import PlatformServices

public final class HostFilePreviews: PlatformFilePreviews {
    private static let ends = HostReplies<Bool>()
    private let workspace: PlatformWorkspace
    private let window: () -> UInt64

    public init(workspace: PlatformWorkspace, window: @escaping () -> UInt64 = { 0 }) {
        self.workspace = workspace
        self.window = window
    }

    public func show(_ preview: @escaping () -> PlatformFilePreview?) {
        HostMainQueue.async { [workspace, window] in
            guard let preview = preview() else { return }
            let id = Self.ends.add { isRefused in isRefused ? preview.showInFolder(workspace) : preview.closed() }
            loom_file_preview_show(id, window(), preview.file.absoluteString, preview.title.replacingOccurrences(of: "\0", with: "", options: .literal)) { id, isRefused in
                HostMainQueue.async { HostFilePreviews.ends.answer(id, isRefused) }
            }
        }
    }

    public func hide() {
        HostMainQueue.async { loom_file_preview_hide() }
    }
}
#endif

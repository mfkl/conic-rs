import ConicCore
import Foundation

/// Files picked on iOS are outside the app's sandbox: the app reads them
/// through a security-scoped URL, which lasts as long as the process. So
/// each opened file goes to the core with a bookmark as its `uri`, and when
/// the core brings the session back in a later run, it asks to open that
/// `uri` again (`OpenDocument`): the bookmark gives the file back, and its
/// URL is the MRL.
enum Documents {
    private static let scheme = "bookmark:"

    static func locations(for urls: [URL]) -> [Location] {
        urls.map { url in
            _ = url.startAccessingSecurityScopedResource()
            let bookmark = try? url.bookmarkData(
                options: [], includingResourceValuesForKeys: nil, relativeTo: nil)
            return Location(
                mrl: url.absoluteString,
                title: url.deletingPathExtension().lastPathComponent,
                uri: bookmark.map { scheme + $0.base64EncodedString() })
        }
    }

    static func perform(_ effect: PlatformEffect) -> PlatformOutput {
        switch effect {
        case .openDocument(let uri):
            guard let url = resolve(uri) else { return .failed }
            return .opened(mrl: url.absoluteString)
        }
    }

    private static func resolve(_ uri: String) -> URL? {
        guard uri.hasPrefix(scheme), let data = Data(base64Encoded: String(uri.dropFirst(scheme.count)))
        else { return nil }
        var stale = false
        guard
            let url = try? URL(
                resolvingBookmarkData: data, options: [], relativeTo: nil, bookmarkDataIsStale: &stale)
        else { return nil }
        _ = url.startAccessingSecurityScopedResource()
        return url
    }
}

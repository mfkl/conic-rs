import ConicCore
import Foundation

func stateDirectory() -> String? {
    guard
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)
            .first
    else { return nil }
    let dir = base.appendingPathComponent(desktopLabels().appName, isDirectory: true)
    do {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    } catch {
        return nil
    }
    return dir.path
}

import AppKit
import ConicCore
import SwiftUI

@main
struct ConicApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    private let labels = desktopLabels()

    var body: some Scene {
        Window(labels.appName, id: "player") {
            switch delegate.player {
            case .success(let player): MacPlayerView(player: player)
            case .failure(let error): Text(String(describing: error)).padding()
            }
        }
        .defaultSize(width: 960, height: 540)
        .commands {
            CommandGroup(replacing: .newItem) {
                if case .success(let player) = delegate.player {
                    Button(labels.openFiles, action: player.openPanel)
                        .keyboardShortcut("o")
                }
            }
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    let player = Result { try MacPlayer() }

    func application(_ application: NSApplication, open urls: [URL]) {
        try? player.get().open(urls)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let files = CommandLine.arguments.dropFirst().filter {
            !$0.hasPrefix("-") && FileManager.default.fileExists(atPath: $0)
        }
        if !files.isEmpty {
            try? player.get().open(files.map { URL(fileURLWithPath: $0) })
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }
}

private struct MacPlayerView: View {
    let player: MacPlayer

    var body: some View {
        let model = player.model
        PlayerView(
            model: model, surface: player.surface,
            actions: PlayerActions(
                openLabel: player.labels.openFiles, open: player.openPanel,
                toggleFullScreen: player.toggleFullScreen),
            touch: false, volumeControls: true
        )
        .frame(minWidth: 480, minHeight: 270)
        .navigationTitle(windowTitle(title: model.screen?.title ?? ""))
        .dropDestination(for: URL.self) { urls, _ in
            player.open(urls)
            return true
        }
        .onChange(of: model.chromeVisible) { _, visible in
            if !visible && model.fullScreen { NSCursor.setHiddenUntilMouseMoves(true) }
        }
    }
}

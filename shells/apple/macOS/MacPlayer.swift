import AppKit
import ConicCore

final class MacPlayer {
    let surface = VideoSurface()
    let model: PlayerModel
    let labels = desktopLabels()
    private var keyMonitor: Any?
    private var observers: [NSObjectProtocol] = []

    init() throws {
        model = try PlayerModel(videoView: surface.handle, stateDir: stateDirectory())
        keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            self?.keyDown(event) ?? event
        }
        let center = NotificationCenter.default
        for (name, fullScreen) in [
            (NSWindow.didEnterFullScreenNotification, true),
            (NSWindow.didExitFullScreenNotification, false),
        ] {
            observers.append(
                center.addObserver(forName: name, object: nil, queue: .main) { [weak self] note in
                    guard let self, (note.object as? NSWindow) === self.window else { return }
                    self.model.fullScreen = fullScreen
                })
        }
    }

    deinit {
        if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
    }

    private var window: NSWindow? { surface.view.window }

    private func keyDown(_ event: NSEvent) -> NSEvent? {
        guard event.window === window, NSApp.modalWindow == nil,
            let key = coreKey(keyCode: event.keyCode, characters: event.charactersIgnoringModifiers)
        else { return event }
        let flags = event.modifierFlags
        let modifiers = Modifiers(
            command: flags.contains(.command), shift: flags.contains(.shift), alt: flags.contains(.option))
        switch model.key(key, modifiers) {
        case .unhandled: return event
        case .handled: return nil
        case .toggleFullScreen: toggleFullScreen()
        case .exitFullScreen: if model.fullScreen { toggleFullScreen() }
        case .openFiles: openPanel()
        case .openFolder, .back: return event
        }
        return nil
    }

    func toggleFullScreen() {
        window?.toggleFullScreen(nil)
    }

    func openPanel() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        model.menuOpen = true
        defer { model.menuOpen = false }
        if panel.runModal() == .OK {
            open(panel.urls)
        }
    }

    func open(_ urls: [URL]) {
        let paths = urls.filter(\.isFileURL).map(\.path)
        guard !paths.isEmpty else { return }
        model.session.openPaths(paths: paths, start: 0)
        window?.makeKeyAndOrderFront(nil)
    }
}

import AVFoundation
import ConicCore
import SwiftUI
import UIKit
import UniformTypeIdentifiers

@main
struct ConicApp: App {
    @State private var player = Result { try IOSPlayer() }

    var body: some Scene {
        WindowGroup {
            switch player {
            case .success(let player): IOSPlayerView(player: player)
            case .failure(let error): Text(String(describing: error)).padding()
            }
        }
    }
}

final class IOSPlayer {
    let surface = VideoSurface()
    let model: PlayerModel

    init() throws {
        let audio = AVAudioSession.sharedInstance()
        try? audio.setCategory(.playback, mode: .moviePlayback)
        try? audio.setActive(true)
        model = try PlayerModel(videoView: surface.handle, stateDir: stateDirectory())
    }

    func open(_ urls: [URL]) {
        guard !urls.isEmpty else { return }
        model.session.openLocations(items: Documents.locations(for: urls), start: 0)
    }
}

private struct IOSPlayerView: View {
    let player: IOSPlayer
    @State private var picking = false
    @State private var inBackground = false
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        let model = player.model
        PlayerView(
            model: model, surface: player.surface,
            actions: PlayerActions(
                openLabel: model.labels.open, open: { picking = true },
                toggleFullScreen: { model.fullScreen.toggle() }),
            touch: true, volumeControls: UIDevice.current.userInterfaceIdiom != .phone
        )
        .fileImporter(isPresented: $picking, allowedContentTypes: [.item], allowsMultipleSelection: true) {
            if case .success(let urls) = $0 { player.open(urls) }
        }
        .statusBarHidden(model.fullScreen)
        .persistentSystemOverlays(model.fullScreen ? .hidden : .automatic)
        .onChange(of: scenePhase) { _, phase in
            // iOS forbids rendering in the background: the video goes, the
            // sound plays on.
            switch phase {
            case .background:
                inBackground = true
                model.session.surfaceDestroyed()
            case .active where inBackground:
                inBackground = false
                model.session.surfaceAttached()
            default: break
            }
        }
    }
}

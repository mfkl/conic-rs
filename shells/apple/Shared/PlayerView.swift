import ConicCore
import SwiftUI

struct PlayerActions {
    var openLabel: String
    var open: () -> Void
    var toggleFullScreen: () -> Void
}

struct PlayerView: View {
    let model: PlayerModel
    let surface: VideoSurface
    let actions: PlayerActions
    let touch: Bool
    let volumeControls: Bool

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            VideoHost(surface: surface).ignoresSafeArea()
            videoArea
            if let placeholder = model.screen?.placeholder {
                Placeholder(text: placeholder, button: model.screen?.openAction, open: actions.open)
            }
            if let screen = model.screen {
                VStack(spacing: 0) {
                    TopOverlay(model: model, screen: screen, actions: actions)
                    Spacer(minLength: 0)
                    ControlBarView(
                        model: model, screen: screen, actions: actions, volumeControls: volumeControls)
                }
                .opacity(model.chromeVisible ? 1 : 0)
                .allowsHitTesting(model.chromeVisible)
                .animation(.easeOut(duration: 0.2), value: model.chromeVisible)
            }
        }
        .onContinuousHover { phase in
            if case .active = phase { model.activity() }
        }
        .preferredColorScheme(.dark)
    }

    @ViewBuilder private var videoArea: some View {
        let area = Color.clear.contentShape(Rectangle()).ignoresSafeArea()
        if touch {
            area.onTapGesture { model.tapVideo() }
        } else {
            area
                .onTapGesture(count: 2) { actions.toggleFullScreen() }
                .onTapGesture { model.activity() }
        }
    }
}

private struct Placeholder: View {
    let text: String
    let button: String?
    let open: () -> Void

    var body: some View {
        VStack(spacing: 16) {
            Text(text)
                .foregroundStyle(Theme.foreground.opacity(0.8))
                .multilineTextAlignment(.center)
            if let button {
                Button(button, action: open)
                    .buttonStyle(.borderedProminent)
                    .tint(Theme.accent)
            }
        }
        .padding(32)
    }
}

private struct TopOverlay: View {
    let model: PlayerModel
    let screen: PlayerScreen
    let actions: PlayerActions

    var body: some View {
        GeometryReader { geometry in
            let top = topBar(width: Float(geometry.size.width), canGoBack: false)
            ZStack(alignment: .topLeading) {
                LinearGradient(
                    colors: [.black.opacity(0.7), .clear], startPoint: .top, endPoint: .bottom
                )
                .ignoresSafeArea(edges: .top)
                if let title = top.title?.cg {
                    Text(screen.title)
                        .font(Theme.title)
                        .foregroundStyle(Theme.foreground)
                        .lineLimit(1)
                        .truncationMode(.tail)
                        .frame(width: title.width, height: title.height, alignment: .leading)
                        .position(x: title.midX, y: title.midY)
                }
                if let hit = top.hits.first(where: { $0.part == .more }), let control = model.control(.more) {
                    MenuButton(hit: hit, control: control) {
                        Button(actions.openLabel, action: actions.open)
                        Divider()
                        TrackMenus(model: model, screen: screen)
                        Divider()
                        Button(model.control(.fullScreen)?.label ?? "", action: actions.toggleFullScreen)
                    }
                }
            }
        }
        .frame(height: CGFloat(topBarHeight()))
        .onHover { model.pointerOverChrome = $0 }
    }
}

private struct ControlBarView: View {
    let model: PlayerModel
    let screen: PlayerScreen
    let actions: PlayerActions
    let volumeControls: Bool

    var body: some View {
        GeometryReader { geometry in
            let bar = controlBar(width: Float(geometry.size.width), volumeControls: volumeControls)
            ZStack(alignment: .topLeading) {
                LinearGradient(
                    colors: [.clear, .black.opacity(0.8)], startPoint: .top, endPoint: .bottom
                )
                .ignoresSafeArea(edges: .bottom)
                TimelineView(.animation(minimumInterval: 1.0 / 30, paused: !model.clockRuns)) { _ in
                    timeline(bar, now: clockNowUs())
                }
                ForEach(bar.hits.filter { $0.part != .seek }, id: \.part) { hit in
                    if let control = model.control(hit.part) {
                        self.control(hit, control)
                    }
                }
            }
        }
        .frame(height: CGFloat(controlBarHeight()))
        .onHover { model.pointerOverChrome = $0 }
    }

    private func timeline(_ bar: ControlBar, now: Int64) -> some View {
        let elapsed = elapsedText(timepoint: screen.timepoint, drag: screen.drag, nowUs: now)
        return ZStack(alignment: .topLeading) {
            if screen.timepoint != nil {
                time(elapsed ?? "", in: bar.elapsed.cg, alignment: .leading)
                time(screen.lengthText, in: bar.length.cg, alignment: .trailing)
            }
            if let seek = bar.hits.first(where: { $0.part == .seek }) {
                BarSlider(
                    hit: seek,
                    value: screen.canSeek
                        ? seekPosition(timepoint: screen.timepoint, drag: screen.drag, nowUs: now) : 0,
                    enabled: screen.canSeek, knobAlways: false, dragging: model.dragging(.seek),
                    label: model.labels.seek, valueText: elapsed,
                    onChange: { model.drag(.seek, to: $0) }, onEnd: model.endDrag)
            }
        }
    }

    private func time(_ text: String, in rect: CGRect, alignment: Alignment) -> some View {
        Text(text)
            .font(Theme.time)
            .foregroundStyle(Theme.foreground)
            .frame(width: rect.width, height: rect.height, alignment: alignment)
            .position(x: rect.midX, y: rect.midY)
    }

    @ViewBuilder private func control(_ hit: Hit, _ control: Control) -> some View {
        switch hit.part {
        case .volume:
            BarSlider(
                hit: hit, value: screen.volume.level, enabled: true, knobAlways: true,
                dragging: model.dragging(.volume), label: control.label, valueText: nil,
                onChange: { model.drag(.volume, to: $0) }, onEnd: model.endDrag)
        case .playPause:
            PlayButton(hit: hit, control: control) { model.press(.playPause) }
        case .tracks:
            MenuButton(hit: hit, control: control) {
                TrackMenus(model: model, screen: screen)
            }
        case .fullScreen:
            IconButton(hit: hit, control: control, action: actions.toggleFullScreen)
        default:
            IconButton(hit: hit, control: control) { model.press(hit.part) }
        }
    }
}

private struct TrackMenus: View {
    let model: PlayerModel
    let screen: PlayerScreen

    var body: some View {
        Menu(model.labels.audio) {
            tracks(screen.audioTracks, select: model.selectAudio)
        }
        .disabled(screen.audioTracks.isEmpty)
        Menu(model.labels.subtitles) {
            tracks(screen.subtitleTracks, select: model.selectSubtitle)
        }
        .disabled(screen.subtitleTracks.isEmpty)
    }

    private func tracks(_ tracks: [TrackOption], select: @escaping (TrackOption) -> Void) -> some View {
        ForEach(Array(tracks.enumerated()), id: \.offset) { _, track in
            Button {
                select(track)
            } label: {
                if track.selected {
                    Label(track.label, systemImage: "checkmark")
                } else {
                    Text(track.label)
                }
            }
        }
    }
}

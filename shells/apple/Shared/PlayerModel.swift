import ConicCore
import Foundation
import Observation

@Observable
final class PlayerModel {
    private(set) var screen: PlayerScreen?
    private(set) var chromeVisible = true
    var fullScreen = false {
        didSet {
            session.setFullScreen(fullScreen: fullScreen)
            updateChrome()
        }
    }
    var pointerOverChrome = false {
        didSet { updateChrome() }
    }
    var menuOpen = false {
        didSet { updateChrome() }
    }

    let labels = playerLabels()

    @ObservationIgnored let session: PlayerSession
    @ObservationIgnored private let chrome = Chrome()
    @ObservationIgnored private var timer: Timer?

    init(videoView: UInt64, stateDir: String?) throws {
        let observer = Observer()
        session = try PlayerSession.withView(
            observer: observer, libvlcArgs: [], stateDir: stateDir, view: videoView)
        observer.model = self
        observer.flush()
        let timer = Timer(timeInterval: 0.25, repeats: true) { [weak self] _ in
            self?.updateChrome()
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
    }

    deinit {
        timer?.invalidate()
    }

    func control(_ part: Part) -> Control? {
        screen?.controls.first { $0.part == part }
    }

    func dragging(_ part: Part) -> Bool {
        switch (screen?.drag, part) {
        case (.seek, .seek), (.volume, .volume): return true
        default: return false
        }
    }

    var clockRuns: Bool { screen?.timepoint?.systemDateUs != nil && screen?.drag == nil }

    func activity() {
        chrome.activity(nowUs: clockNowUs())
        updateChrome()
    }

    func tapVideo() {
        chrome.toggle(nowUs: clockNowUs())
        updateChrome()
    }

    func press(_ part: Part) {
        activity()
        session.press(part: part)
    }

    func drag(_ part: Part, to value: Float) {
        session.drag(part: part, value: value)
        activity()
    }

    func endDrag() {
        session.endDrag()
        activity()
    }

    func selectAudio(_ track: TrackOption) {
        if let id = track.id { session.selectAudio(id: id) }
    }

    func selectSubtitle(_ track: TrackOption) {
        session.selectSubtitle(id: track.id)
    }

    func key(_ key: Key, _ modifiers: Modifiers) -> KeyResult {
        activity()
        return session.key(key: key, modifiers: modifiers)
    }

    fileprivate func apply(_ screen: PlayerScreen) {
        self.screen = screen
        updateChrome()
    }

    fileprivate func perform(_ request: PlatformRequest) {
        let session = self.session
        DispatchQueue.global(qos: .userInitiated).async {
            session.resolve(id: request.id, output: Documents.perform(request.effect))
        }
    }

    private func updateChrome() {
        let visible = chrome.update(
            nowUs: clockNowUs(), status: screen?.status ?? .idle, pointerOverChrome: pointerOverChrome,
            interacting: screen?.drag != nil || menuOpen)
        if visible != chromeVisible { chromeVisible = visible }
    }
}

/// Receives the core's screens and requests on the player thread and hands
/// them to the model on the main thread, in order. Holds them until the
/// model exists: the first screen comes while the session starts.
private final class Observer: ScreenObserver, @unchecked Sendable {
    private let lock = NSLock()
    private var pending: [(PlayerModel) -> Void] = []
    weak var model: PlayerModel?

    func onScreen(screen: PlayerScreen) {
        post { $0.apply(screen) }
    }

    func onRequest(request: PlatformRequest) {
        post { $0.perform(request) }
    }

    private func post(_ f: @escaping (PlayerModel) -> Void) {
        lock.lock()
        pending.append(f)
        lock.unlock()
        DispatchQueue.main.async { self.flush() }
    }

    func flush() {
        guard let model else { return }
        lock.lock()
        let work = pending
        pending.removeAll()
        lock.unlock()
        for f in work { f(model) }
    }
}

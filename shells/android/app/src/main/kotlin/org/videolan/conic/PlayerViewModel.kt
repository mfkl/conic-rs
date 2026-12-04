package org.videolan.conic

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import org.videolan.conic.core.NowPlaying
import org.videolan.conic.core.PlatformRequest
import org.videolan.conic.core.PlayerScreen
import org.videolan.conic.core.PlayerSession
import org.videolan.conic.core.ScreenObserver
import org.videolan.conic.core.VideoSurfaces

/**
 * Holds the core's player session and its latest screen state, and performs
 * the platform requests the core makes. Starts the [PlaybackService] when the
 * core says playback must keep the app running. No logic.
 */
class PlayerViewModel(app: Application) : AndroidViewModel(app) {
    private val _screen = MutableStateFlow<PlayerScreen?>(null)
    val screen: StateFlow<PlayerScreen?> = _screen

    // Requests arrive on the player thread, possibly before `session` is set.
    private val requests = Channel<PlatformRequest>(Channel.UNLIMITED)

    val session: PlayerSession

    init {
        VideoSurfaces.load()
        session = PlayerSession(
            object : ScreenObserver {
                override fun onScreen(screen: PlayerScreen) {
                    _screen.value = screen
                }

                override fun onRequest(request: PlatformRequest) {
                    requests.trySend(request)
                }
            },
            emptyList(),
            app.filesDir.path,
        )
        Playback.attach(session, screen)
        viewModelScope.launch {
            screen.map { it?.nowPlaying }.distinctUntilChanged().collect {
                if (it == NowPlaying.PLAYING) Playback.startService(app)
            }
        }
        val effects = PlatformEffects(app)
        viewModelScope.launch(Dispatchers.IO) {
            for (request in requests) {
                session.resolve(request.id, effects.perform(request.effect))
            }
        }
    }

    override fun onCleared() {
        Playback.detach(getApplication())
        requests.close()
        session.destroy()
    }
}

package org.videolan.conic

import androidx.lifecycle.ViewModel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import org.videolan.conic.core.PlayerScreen
import org.videolan.conic.core.PlayerSession
import org.videolan.conic.core.ScreenObserver
import org.videolan.conic.core.VideoSurfaces

/** Holds the core's player session and its latest screen state. No logic. */
class PlayerViewModel : ViewModel() {
    private val _screen = MutableStateFlow<PlayerScreen?>(null)
    val screen: StateFlow<PlayerScreen?> = _screen

    val session: PlayerSession

    init {
        VideoSurfaces.load()
        session = PlayerSession(
            object : ScreenObserver {
                override fun onScreen(screen: PlayerScreen) {
                    _screen.value = screen
                }
            },
            emptyList(),
        )
    }

    override fun onCleared() {
        session.destroy()
    }
}

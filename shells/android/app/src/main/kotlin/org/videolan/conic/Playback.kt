package org.videolan.conic

import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import kotlinx.coroutines.flow.StateFlow
import org.videolan.conic.core.PlayerScreen
import org.videolan.conic.core.PlayerSession

/**
 * The live player session, shared by the view model that owns it and the
 * [PlaybackService] that shows it in the system's media controls.
 */
object Playback {
    @Volatile
    var session: PlayerSession? = null
        private set

    @Volatile
    var screen: StateFlow<PlayerScreen?>? = null
        private set

    fun attach(session: PlayerSession, screen: StateFlow<PlayerScreen?>) {
        this.session = session
        this.screen = screen
    }

    /** The session is going away: so do its notification and service. */
    fun detach(context: Context) {
        session = null
        screen = null
        context.stopService(Intent(context, PlaybackService::class.java))
    }

    /** Start the service, which keeps the app running while it plays. */
    fun startService(context: Context) {
        val intent = Intent(context, PlaybackService::class.java)
        try {
            if (Build.VERSION.SDK_INT >= 26) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        } catch (e: IllegalStateException) {
            // Android 12+ refuses it from the background; playback goes on
            // for as long as the app does.
            Log.w("conic", "cannot start the playback service", e)
        }
    }
}

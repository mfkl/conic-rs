package org.videolan.conic

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.IBinder
import android.os.SystemClock
import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import org.videolan.conic.core.NowPlaying
import org.videolan.conic.core.PlaybackStatus
import org.videolan.conic.core.PlayerScreen
import org.videolan.conic.core.clockNowUs
import org.videolan.conic.core.playerLabels
import org.videolan.conic.core.timeAt
import kotlin.math.abs

/**
 * Shows the session in the system's media controls (a media notification
 * and a [MediaSession]) and, while it plays, keeps the app running as a
 * foreground service. What shows and when comes from the core's screen
 * state ([PlayerScreen.nowPlaying]); buttons go back to the core as intents.
 */
class PlaybackService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private lateinit var mediaSession: MediaSession
    private lateinit var notifications: NotificationManager
    private val labels = playerLabels()
    private var foreground = false
    private var shown: Shown? = null
    private var published: Published? = null
    private var metadata: Pair<String, Long>? = null

    /** What the notification shows; it is rebuilt only when this changes. */
    private data class Shown(
        val title: String,
        val text: String,
        val showsPause: Boolean,
        val playPauseLabel: String,
        val canPrevious: Boolean,
        val canNext: Boolean,
        val nowPlaying: NowPlaying,
    )

    /** The playback state last given to the media session. */
    private data class Published(val state: Int, val actions: Long, val positionMs: Long, val speed: Float, val at: Long)

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        notifications = getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= 26) {
            notifications.createNotificationChannel(
                NotificationChannel(CHANNEL, labels.playback, NotificationManager.IMPORTANCE_LOW),
            )
        }
        mediaSession = MediaSession(this, "conic").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() = playPause(wantsPlaying = true)
                override fun onPause() = playPause(wantsPlaying = false)
                override fun onSkipToNext() { Playback.session?.next() }
                override fun onSkipToPrevious() { Playback.session?.previous() }
                override fun onSeekTo(pos: Long) { Playback.session?.seekTo(pos * 1000) }
                override fun onStop() = playPause(wantsPlaying = false)
            })
            setSessionActivity(openApp())
            isActive = true
        }
        val screen = Playback.screen
        if (screen != null) {
            scope.launch { screen.collect(::render) }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Started with startForegroundService (the view model, or a
        // notification button): Android wants startForeground at once.
        val screen = Playback.screen?.value
        startForeground(notification(screen ?: return stopNow()))
        when (intent?.action) {
            ACTION_PLAY_PAUSE -> Playback.session?.playPause()
            ACTION_NEXT -> Playback.session?.next()
            ACTION_PREVIOUS -> Playback.session?.previous()
        }
        shown = null
        render(screen)
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        scope.cancel()
        mediaSession.release()
        notifications.cancel(NOTIFICATION_ID)
        super.onDestroy()
    }

    /** No session (the process restarted): show something, as Android requires, and go. */
    private fun stopNow(): Int {
        startForeground(
            builder().setContentTitle(getString(R.string.app_name)).build(),
        )
        stop()
        return START_NOT_STICKY
    }

    private fun stop() {
        stopForegroundCompat(remove = true)
        foreground = false
        stopSelf()
    }

    private fun playPause(wantsPlaying: Boolean) {
        val screen = Playback.screen?.value ?: return
        if (screen.showsPause != wantsPlaying) Playback.session?.playPause()
    }

    private fun render(screen: PlayerScreen?) {
        if (screen == null || screen.nowPlaying == NowPlaying.HIDDEN || Playback.session == null) {
            stop()
            return
        }
        publish(screen)
        val next = Shown(
            screen.title, screen.queueText, screen.showsPause, screen.playPauseLabel,
            screen.canPrevious, screen.canNext, screen.nowPlaying,
        )
        if (next == shown) return
        shown = next
        val notification = notification(screen)
        if (screen.nowPlaying == NowPlaying.PLAYING) {
            startForeground(notification)
        } else {
            // Paused: the notification stays, and can be swiped away.
            if (foreground) stopForegroundCompat(remove = false)
            foreground = false
            notifications.notify(NOTIFICATION_ID, notification)
        }
    }

    private fun startForeground(notification: Notification) {
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                startForeground(NOTIFICATION_ID, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
            foreground = true
        } catch (e: IllegalStateException) {
            // Android 12+ refuses it from the background without a user action.
            Log.w("conic", "cannot run the playback service in the foreground", e)
            notifications.notify(NOTIFICATION_ID, notification)
        }
    }

    @Suppress("DEPRECATION")
    private fun stopForegroundCompat(remove: Boolean) {
        if (Build.VERSION.SDK_INT >= 24) {
            stopForeground(if (remove) STOP_FOREGROUND_REMOVE else STOP_FOREGROUND_DETACH)
        } else {
            stopForeground(remove)
        }
    }

    /**
     * The media session's state, from which Android 13+ draws its media
     * controls. Its position runs from `at` at `speed`, so it is published
     * again only when that drifts from the core's timepoint.
     */
    private fun publish(screen: PlayerScreen) {
        val tp = screen.timepoint
        val now = SystemClock.elapsedRealtime()
        val state = when (screen.status) {
            PlaybackStatus.PLAYING -> PlaybackState.STATE_PLAYING
            PlaybackStatus.PAUSED -> PlaybackState.STATE_PAUSED
            PlaybackStatus.LOADING -> PlaybackState.STATE_BUFFERING
            else -> PlaybackState.STATE_STOPPED
        }
        var actions = PlaybackState.ACTION_PLAY_PAUSE or PlaybackState.ACTION_PLAY or
            PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_STOP
        if (screen.canSeek) actions = actions or PlaybackState.ACTION_SEEK_TO
        if (screen.canNext) actions = actions or PlaybackState.ACTION_SKIP_TO_NEXT
        if (screen.canPrevious) actions = actions or PlaybackState.ACTION_SKIP_TO_PREVIOUS
        val positionMs = tp?.let { timeAt(it, clockNowUs()) / 1000 } ?: 0L
        val speed = if (tp?.systemDateUs != null) tp.rate.toFloat() else 0f
        val last = published
        if (last != null && last.state == state && last.actions == actions && last.speed == speed) {
            val expected = last.positionMs + ((now - last.at) * last.speed).toLong()
            if (abs(expected - positionMs) < DRIFT_MS) return
        }
        val nextMetadata = screen.title to (tp?.lengthUs ?: 0L) / 1000
        if (nextMetadata != metadata) {
            metadata = nextMetadata
            mediaSession.setMetadata(
                MediaMetadata.Builder()
                    .putString(MediaMetadata.METADATA_KEY_TITLE, nextMetadata.first)
                    .putLong(MediaMetadata.METADATA_KEY_DURATION, nextMetadata.second)
                    .build(),
            )
        }
        mediaSession.setPlaybackState(
            PlaybackState.Builder().setActions(actions).setState(state, positionMs, speed, now).build(),
        )
        published = Published(state, actions, positionMs, speed, now)
    }

    private fun notification(screen: PlayerScreen): Notification {
        val playPauseIcon = if (screen.showsPause) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play
        return builder()
            .setContentTitle(screen.title)
            .setContentText(screen.queueText)
            .setOngoing(screen.nowPlaying == NowPlaying.PLAYING)
            .addAction(action(android.R.drawable.ic_media_previous, labels.previous, ACTION_PREVIOUS, screen.canPrevious))
            .addAction(action(playPauseIcon, screen.playPauseLabel, ACTION_PLAY_PAUSE, true))
            .addAction(action(android.R.drawable.ic_media_next, labels.next, ACTION_NEXT, screen.canNext))
            .setStyle(Notification.MediaStyle().setMediaSession(mediaSession.sessionToken).setShowActionsInCompactView(0, 1, 2))
            .build()
    }

    @Suppress("DEPRECATION")
    private fun builder(): Notification.Builder =
        (if (Build.VERSION.SDK_INT >= 26) Notification.Builder(this, CHANNEL) else Notification.Builder(this))
            .setSmallIcon(android.R.drawable.ic_media_play)
            .setContentIntent(openApp())
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setShowWhen(false)

    private fun action(icon: Int, label: String, action: String, enabled: Boolean): Notification.Action {
        val intent = if (enabled) {
            val start = Intent(this, PlaybackService::class.java).setAction(action)
            if (Build.VERSION.SDK_INT >= 26) {
                PendingIntent.getForegroundService(this, action.hashCode(), start, PendingIntent.FLAG_IMMUTABLE)
            } else {
                PendingIntent.getService(this, action.hashCode(), start, PendingIntent.FLAG_IMMUTABLE)
            }
        } else {
            null
        }
        return Notification.Action.Builder(Icon.createWithResource(this, icon), label, intent).build()
    }

    private fun openApp(): PendingIntent = PendingIntent.getActivity(
        this, 0,
        Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_IMMUTABLE,
    )

    companion object {
        private const val CHANNEL = "playback"
        private const val NOTIFICATION_ID = 1
        private const val DRIFT_MS = 500L
        private const val ACTION_PLAY_PAUSE = "org.videolan.conic.PLAY_PAUSE"
        private const val ACTION_NEXT = "org.videolan.conic.NEXT"
        private const val ACTION_PREVIOUS = "org.videolan.conic.PREVIOUS"
    }
}

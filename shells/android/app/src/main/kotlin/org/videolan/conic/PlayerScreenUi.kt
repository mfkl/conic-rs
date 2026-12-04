package org.videolan.conic

import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledIconButton
import androidx.compose.material3.IconButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import org.videolan.conic.core.PlayerScreen
import org.videolan.conic.core.PlayerSession
import org.videolan.conic.core.TrackOption
import org.videolan.conic.core.VideoSize
import org.videolan.conic.core.VideoSurfaces
import org.videolan.conic.core.clockNowUs
import org.videolan.conic.core.fitVideo
import org.videolan.conic.core.playerLabels
import org.videolan.conic.core.formatTime
import org.videolan.conic.core.positionAt
import org.videolan.conic.core.timeAt

private const val TEN_SECONDS_US = 10_000_000L

@Composable
fun PlayerScreenUi(vm: PlayerViewModel, onOpen: () -> Unit) {
    val screen by vm.screen.collectAsState()
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        Video(vm.session, screen?.videoSize)
        Controls(vm.session, screen, onOpen, Modifier.align(Alignment.BottomCenter))
        screen?.title?.takeIf { it.isNotEmpty() }?.let {
            Text(
                it,
                color = Color.White,
                fontSize = 18.sp,
                modifier = Modifier.align(Alignment.TopStart).safeDrawingPadding().padding(16.dp),
            )
        }
    }
}

/** The SurfaceView libvlc renders into, placed where the core says. */
@Composable
private fun Video(session: PlayerSession, size: VideoSize?) {
    val callback = remember(session) {
        object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) = VideoSurfaces.attach(session, holder.surface)
            override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = Unit
            override fun surfaceDestroyed(holder: SurfaceHolder) = session.surfaceDestroyed()
        }
    }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val rect = fitVideo(size, constraints.maxWidth, constraints.maxHeight)
        val density = LocalDensity.current
        AndroidView(
            factory = { context -> SurfaceView(context).apply { holder.addCallback(callback) } },
            // The buffer at the video's size, so the compositor scales it.
            update = { view -> size?.let { view.holder.setFixedSize(it.width.toInt(), it.height.toInt()) } },
            modifier = Modifier
                .offset { IntOffset(rect.x, rect.y) }
                .requiredSize(with(density) { rect.width.toDp() }, with(density) { rect.height.toDp() }),
        )
    }
}

@Composable
private fun Controls(session: PlayerSession, screen: PlayerScreen?, onOpen: () -> Unit, modifier: Modifier) {
    val timepoint = screen?.timepoint
    var now by remember { mutableLongStateOf(clockNowUs()) }
    // Animate from the timepoint while the clock runs; no per-frame state from the core.
    LaunchedEffect(timepoint) {
        now = clockNowUs()
        if (timepoint?.systemDateUs != null) {
            while (true) {
                withFrameNanos { }
                now = clockNowUs()
            }
        }
    }
    val labels = remember { playerLabels() }
    var dragging by remember { mutableStateOf<Float?>(null) }
    val position = timepoint?.let { positionAt(it, now) }?.toFloat() ?: 0f
    val timeText = timepoint?.let { formatTime(timeAt(it, now)) } ?: formatTime(0)

    Column(
        modifier
            .fillMaxWidth()
            .background(Brush.verticalGradient(listOf(Color.Transparent, Color(0xCC000000))))
            .safeDrawingPadding()
            .padding(horizontal = 16.dp, vertical = 8.dp),
    ) {
        screen?.errorText?.let { Text(it, color = Color(0xFFFF8A80)) }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(timeText, color = Color.White, fontSize = 13.sp)
            Slider(
                value = dragging ?: position,
                onValueChange = { dragging = it },
                onValueChangeFinished = {
                    val length = timepoint?.lengthUs ?: 0L
                    dragging?.let { session.seekTo((it * length).toLong()) }
                    dragging = null
                },
                enabled = screen?.canSeek == true,
                modifier = Modifier.weight(1f).padding(horizontal = 8.dp),
            )
            Text(screen?.lengthText ?: "", color = Color.White, fontSize = 13.sp)
        }
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TextButton(onClick = onOpen) { Text("Open") }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Glyph("⏮", labels.previous, screen?.canPrevious == true) { session.previous() }
                Glyph("↺", "Back 10 seconds", screen?.canSeek == true) { session.seekBy(-TEN_SECONDS_US) }
                FilledIconButton(
                    onClick = { session.playPause() },
                    enabled = screen?.playPauseEnabled == true,
                    shape = CircleShape,
                    modifier = Modifier.semantics { contentDescription = screen?.playPauseLabel ?: "" },
                ) { Text(if (screen?.showsPause == true) "⏸" else "▶", fontSize = 20.sp) }
                Glyph("↻", "Forward 10 seconds", screen?.canSeek == true) { session.seekBy(TEN_SECONDS_US) }
                Glyph("⏭", labels.next, screen?.canNext == true) { session.next() }
            }
            Row {
                Tracks("Audio", screen?.audioTracks.orEmpty()) { it.id?.let(session::selectAudio) }
                Tracks("Subtitles", screen?.subtitleTracks.orEmpty()) { session.selectSubtitle(it.id) }
            }
        }
        screen?.queueText?.takeIf { it.isNotEmpty() }?.let {
            Text(it, color = Color.LightGray, fontSize = 12.sp, modifier = Modifier.align(Alignment.End))
        }
    }
}

@Composable
private fun Glyph(glyph: String, label: String, enabled: Boolean, onClick: () -> Unit) {
    IconButton(onClick = onClick, enabled = enabled, modifier = Modifier.semantics { contentDescription = label }) {
        Text(glyph, fontSize = 22.sp, color = if (enabled) Color.White else Color.Gray)
    }
}

@Composable
private fun Tracks(title: String, options: List<TrackOption>, onSelect: (TrackOption) -> Unit) {
    if (options.isEmpty()) return
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton(onClick = { open = true }) { Text(title) }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            options.forEach { option ->
                DropdownMenuItem(
                    text = { Text((if (option.selected) "✓ " else "    ") + option.label) },
                    onClick = {
                        open = false
                        onSelect(option)
                    },
                )
            }
        }
    }
}

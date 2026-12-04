package org.videolan.conic

import android.content.Context
import android.net.Uri
import org.videolan.conic.core.PlatformEffect
import org.videolan.conic.core.PlatformOutput

/** Performs the core's platform requests with Android's APIs. No decisions. */
class PlatformEffects(private val context: Context) {
    fun perform(effect: PlatformEffect): PlatformOutput = when (effect) {
        is PlatformEffect.OpenDocument -> openDocument(Uri.parse(effect.uri))
    }

    /** Needs the read grant MainActivity persisted when the document was picked. */
    private fun openDocument(uri: Uri): PlatformOutput = try {
        context.contentResolver.openFileDescriptor(uri, "r")?.detachFd()
            ?.let { PlatformOutput.Opened("fd://$it") }
            ?: PlatformOutput.Failed
    } catch (_: Exception) {
        PlatformOutput.Failed
    }
}

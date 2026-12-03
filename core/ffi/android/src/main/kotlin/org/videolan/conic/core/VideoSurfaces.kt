package org.videolan.conic.core

import android.view.Surface

/**
 * Loads the native libraries in the order libvlc needs, and holds the one
 * hand-written JNI entry point.
 *
 * libvlc.so's own JNI_OnLoad hands it the Java VM (MediaCodec, AudioTrack and
 * AAudio need it), so it is loaded with System.loadLibrary before the core.
 */
object VideoSurfaces {
    init {
        try {
            System.loadLibrary("c++_shared")
        } catch (_: UnsatisfiedLinkError) {
            // Builds with the C++ runtime linked in do not ship it.
        }
        System.loadLibrary("vlc")
        System.loadLibrary("conic_ffi")
    }

    /** Call before creating a [PlayerSession]. */
    fun load() = Unit

    /** Give [session] this surface to render to, then tell it. */
    fun attach(session: PlayerSession, surface: Surface) {
        nativeAttach(session.surfaceId().toLong(), surface)
        session.surfaceAttached()
    }

    @JvmStatic
    private external fun nativeAttach(surfaceId: Long, surface: Surface)
}

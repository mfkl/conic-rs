package org.videolan.conic

import android.app.Application
import org.videolan.conic.core.VideoSurfaces

class ConicApp : Application() {
    override fun onCreate() {
        super.onCreate()
        // Loads the core at process start, so its crash reporting covers
        // everything the process does.
        VideoSurfaces.load()
    }
}

package org.videolan.conic

import android.content.Intent
import android.content.pm.ApplicationInfo
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import org.videolan.conic.core.Location
import org.videolan.conic.core.panicForTest

class MainActivity : ComponentActivity() {
    private val vm: PlayerViewModel by viewModels()

    private val pick = registerForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let(::open)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Creates the app's own folder on shared storage, readable without a
        // permission: adb push test clips to Android/data/org.videolan.conic/files.
        getExternalFilesDir(null)
        if (savedInstanceState == null) handle(intent)
        setContent {
            MaterialTheme(colorScheme = darkColorScheme()) {
                PlayerScreenUi(vm, onOpen = { pick.launch(arrayOf("video/*", "audio/*")) })
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    /** `adb shell am start -n org.videolan.conic/.MainActivity --es path /sdcard/...` or a VIEW intent. */
    private fun handle(intent: Intent?) {
        // Debuggable builds: `--es panic caller` or `--es panic thread` crash
        // the core on purpose, to check crash reports.
        val panic = intent?.getStringExtra("panic")
        if (panic != null && applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0) {
            panicForTest(panic == "thread")
            return
        }
        val path = intent?.getStringExtra("path")
        if (path != null) {
            vm.session.openPaths(listOf(path), 0u)
        } else if (intent?.action == Intent.ACTION_VIEW) {
            intent.data?.let(::open)
        }
    }

    /**
     * Picker and VIEW URIs reach libvlc as a file descriptor. The URI goes
     * along so the core can ask to open it again after a restart; that needs
     * a persisted read grant, which the picker's documents allow.
     */
    private fun open(uri: Uri) {
        try {
            contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (_: SecurityException) {
            // Not persistable (most VIEW intents): it plays now, but not after a restart.
        }
        val fd = try {
            contentResolver.openFileDescriptor(uri, "r")?.detachFd()
        } catch (_: Exception) {
            null
        } ?: return
        val title = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { c -> if (c.moveToFirst()) c.getString(0) else null }
            ?: uri.lastPathSegment.orEmpty()
        vm.session.openLocations(listOf(Location("fd://$fd", title, uri.toString())), 0u)
    }
}

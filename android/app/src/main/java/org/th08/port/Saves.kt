// Save backup on the settings screen: the Rust zip export / import (libth08, saves.rs `bridge`) behind one JSON call,
// with the picked document copied through a file in the app cache (Storage Access Framework, no permission).
package org.th08.port

import android.os.Handler
import android.os.Looper
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONObject

object Saves {
    init {
        System.loadLibrary("th08")
    }

    // saves.rs `MAX_ZIP`.
    const val MAX_ZIP = 256L shl 20

    @JvmStatic
    external fun call(request: String): String
}

sealed interface SaveOutcome {
    data object RecoveryExported : SaveOutcome
    data class Exported(val files: Int) : SaveOutcome
    data class Imported(val files: Int, val backup: String?) : SaveOutcome
    data class Failed(val export: Boolean, val error: String, val backup: String? = null) : SaveOutcome
}

// `gameRunning`: the :game process is alive, so its files may still change; export and import wait.
data class SaveState(
    val gameRunning: Boolean = false,
    val busy: Boolean = false,
    val outcome: SaveOutcome? = null,
    val restoring: Boolean = false,
    val replayTransfer: Boolean = false,
    val recoveryBackup: String? = null,
)

internal class SaveTransfers(private val execute: (() -> Unit) -> Unit, private val publish: (() -> Unit) -> Unit) {
    var state by mutableStateOf(SaveState())
        private set
    var commit by mutableStateOf(0)
        private set
    var settingsCommit = 0
        private set
    var pendingSettings: Boolean? = null
        private set

    private var restoreOwner: Any? = null
    private var replayOwner: Any? = null
    private var replayRunning = false
    var replayCommit by mutableStateOf(0)
        private set
    val replayVersion get() = commit to replayCommit

    fun beginRestore(settings: Boolean, owner: Any): Boolean {
        if (state.busy || state.restoring || state.replayTransfer) return false
        restoreOwner = owner
        pendingSettings = settings
        state = state.copy(restoring = true, outcome = null)
        return true
    }

    fun ownsRestore(owner: Any) = restoreOwner === owner

    fun cancelRestore(owner: Any) {
        if (!ownsRestore(owner)) return
        restoreOwner = null
        pendingSettings = null
        state = state.copy(restoring = false)
    }

    fun restore(owner: Any, job: (Boolean) -> SaveOutcome) {
        if (!ownsRestore(owner)) return
        val settings = checkNotNull(pendingSettings)
        restoreOwner = null
        pendingSettings = null
        run(export = false, settings = settings) { job(settings) }
    }

    fun export(job: () -> SaveOutcome) {
        if (!state.busy && !state.restoring) run(export = true, settings = false, job)
    }

    fun failRestore(error: String, owner: Any) {
        if (!ownsRestore(owner)) return
        cancelRestore(owner)
        state = state.copy(outcome = SaveOutcome.Failed(false, error))
    }

    fun failExport(error: String) {
        state = state.copy(outcome = SaveOutcome.Failed(true, error))
    }

    fun beginReplay(owner: Any): Boolean {
        if (state.restoring || replayOwner != null) return false
        replayOwner = owner
        state = state.copy(replayTransfer = true)
        return true
    }

    fun cancelReplay(owner: Any) {
        if (replayOwner !== owner || replayRunning) return
        replayOwner = null
        state = state.copy(replayTransfer = false)
    }

    fun runReplay(
        owner: Any,
        changesLibrary: Boolean,
        job: () -> Pair<String?, Boolean>,
        finished: (String?, Boolean) -> Unit,
    ): Boolean {
        if (replayOwner !== owner || replayRunning || state.restoring) return false
        replayRunning = true
        execute {
            val (message, failed) = runCatching(job).getOrElse { (it.message ?: it.toString()) to true }
            publish {
                if (changesLibrary) replayCommit++
                replayRunning = false
                cancelReplay(owner)
                finished(message, failed)
            }
        }
        return true
    }

    private fun run(export: Boolean, settings: Boolean, job: () -> SaveOutcome) {
        state = state.copy(busy = true, outcome = null)
        execute {
            val outcome = runCatching(job).getOrElse { SaveOutcome.Failed(export, it.message ?: it.toString()) }
            publish {
                if (!export) {
                    if (settings) settingsCommit = commit + 1
                    commit++
                }
                val recovery = when (outcome) {
                    is SaveOutcome.Imported -> null
                    is SaveOutcome.Failed -> outcome.backup ?: state.recoveryBackup
                    else -> state.recoveryBackup
                }
                state = state.copy(busy = false, restoring = false, outcome = outcome, recoveryBackup = recovery)
            }
        }
    }
}

internal val saveTransfers = SaveTransfers(
    execute = { Thread(it).start() },
    publish = { Handler(Looper.getMainLooper()).post(it) },
)

fun parseSaveReply(s: String, export: Boolean): SaveOutcome {
    val o = JSONObject(s)
    if (o.has("error")) return SaveOutcome.Failed(export, o.getString("error"), o.optString("backup").takeUnless { o.isNull("backup") })
    return if (export) {
        SaveOutcome.Exported(o.getInt("files"))
    } else {
        SaveOutcome.Imported(o.getInt("files"), if (o.isNull("backup")) null else o.getString("backup"))
    }
}

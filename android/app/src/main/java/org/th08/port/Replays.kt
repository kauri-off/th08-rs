//! Replay browser: the Rust list / import / delete (libth08, replays.rs `bridge`) and its list screen.
package org.th08.port

import android.os.Bundle
import androidx.compose.foundation.background
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.lazy.staggeredgrid.LazyVerticalStaggeredGrid
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridCells
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridItemSpan
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.referentialEqualityPolicy
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.DataInputStream
import java.io.File
import java.io.InputStream
import java.nio.file.Files
import java.security.MessageDigest
import java.text.NumberFormat
import java.util.UUID

object Replays {
    init {
        System.loadLibrary("th08")
    }

    // saves.rs `MAX_REPLAY`.
    const val MAX_RPY = 16L shl 20

    @JvmStatic
    external fun call(request: String): String
}

// One file of the list; `error` set = damaged (the other fields are empty). shot / rank / stage are the value texts
// of the `player`, `rank` and `stage` settings, shown with their words.
data class ReplayItem(
    val file: String,
    val path: String,
    val shot: String = "",
    val rank: String = "",
    val stage: String = "",
    val score: Long = 0,
    val date: String = "",
    val name: String = "",
    val slowdown: Double = 0.0,
    val practice: Boolean = false,
    val error: String? = null,
)

data class ReplayState(
    // null = not read yet.
    val items: List<ReplayItem>? = null,
    val byScore: Boolean = false,
    val busy: Boolean = false,
    val message: String? = null,
    val failed: Boolean = false,
    val listError: String? = null,
    val listRevision: Int = 0,
    val transferInProgress: Boolean = false,
) {
    val canUseCards get() = !busy && !transferInProgress && listError == null
    val canImport get() = !busy && !transferInProgress
}

private val replayProcess = UUID.randomUUID().toString()

internal class ReplayLibrary(private val transfers: SaveTransfers) : ViewModel() {
    constructor() : this(saveTransfers)

    private sealed interface Picker {
        data object Import : Picker
        data class Export(
            val file: File,
            val fingerprint: String,
            val process: String,
            val version: Pair<Int, Int>,
            val revision: Int,
            val item: ReplayItem?,
        ) : Picker
    }

    private var picker: Picker? = null
    private var listedVersion = transfers.replayVersion
    var state by mutableStateOf(ReplayState())
        private set
    var mutating by mutableStateOf(false)
        private set
    private var paused = false
    private var loading = false
    private var revision = 0
    private var pending = false
    private var cleared = false
    private var read: (Boolean) -> List<ReplayItem> = { emptyList() }

    fun source(source: (Boolean) -> List<ReplayItem>) {
        read = source
    }

    fun pause(value: Boolean) {
        if (paused == value) return
        paused = value
        if (value && loading) refresh()
        pump()
    }

    fun sort(byScore: Boolean) {
        if (state.byScore == byScore) return
        state = state.copy(byScore = byScore)
        refresh()
    }

    fun refresh() {
        revision++
        pending = true
        pump()
    }

    fun resume() {
        if (picker == null) refresh()
    }

    fun isCurrent(item: ReplayItem) =
        !paused && !pending && state.canUseCards && listedVersion == transfers.replayVersion &&
            state.items.orEmpty().any { it === item }

    fun savePicker(): Bundle? = when (val request = picker) {
        null -> null
        Picker.Import -> Bundle().apply { putBoolean("import", true) }
        is Picker.Export -> Bundle().apply {
            putString("file", request.file.name)
            putString("fingerprint", request.fingerprint)
            putString("process", request.process)
            putInt("saveVersion", request.version.first)
            putInt("replayVersion", request.version.second)
            putInt("revision", request.revision)
        }
    }

    fun restorePicker(saved: Bundle, directory: File) {
        if (picker != null) return
        val request = if (saved.getBoolean("import")) Picker.Import else {
            val name = saved.getString("file") ?: return
            if (name.isEmpty() || name == "." || name == ".." || File(name).name != name) return
            Picker.Export(
                File(directory, name),
                saved.getString("fingerprint") ?: return,
                saved.getString("process") ?: return,
                saved.getInt("saveVersion") to saved.getInt("replayVersion"),
                saved.getInt("revision"),
                null,
            )
        }
        if (transfers.beginReplay(this)) picker = request
    }

    fun beginImport(): Boolean {
        if (state.busy || !transfers.beginReplay(this)) return false
        picker = Picker.Import
        return true
    }

    fun beginExport(item: ReplayItem): Boolean {
        if (!isCurrent(item) || !transfers.beginReplay(this)) return false
        val file = File(item.path)
        val fingerprint = runCatching { exportSnapshot(file).second }.getOrElse {
            transfers.cancelReplay(this)
            failure(it.message ?: it.toString())
            return false
        }
        picker = Picker.Export(file, fingerprint, replayProcess, transfers.replayVersion, revision, item)
        return true
    }

    fun cancelPicker() {
        if (picker == null) return
        picker = null
        transfers.cancelReplay(this)
        refresh()
    }

    fun finishImport(selected: Boolean, conflict: String, job: () -> Pair<String?, Boolean>) {
        if (picker != Picker.Import) {
            if (selected) failure(conflict)
            return
        }
        if (!selected) cancelPicker()
        else {
            picker = null
            if (!runTransfer(changesLibrary = true, job)) failure(conflict)
        }
    }

    fun finishExport(conflict: String, job: ((InputStream) -> Pair<String?, Boolean>)?) {
        val export = picker as? Picker.Export
        if (export == null) {
            if (job != null) failure(conflict)
            return
        }
        val staleList = export.item?.let { export.revision != revision || !isCurrent(it) } ?: false
        val staleVersion = export.process == replayProcess && export.version != transfers.replayVersion
        if (job == null || staleList || staleVersion) {
            cancelPicker()
            if (job != null) failure(conflict)
            return
        }
        picker = null
        val started = runTransfer(changesLibrary = false) {
            val (bytes, fingerprint) = runCatching { exportSnapshot(export.file) }.getOrNull()
                ?: return@runTransfer conflict to true
            if (fingerprint == export.fingerprint) ByteArrayInputStream(bytes).use(job) else conflict to true
        }
        if (!started) failure(conflict)
    }

    private fun exportSnapshot(file: File): Pair<ByteArray, String> {
        val path = file.toPath()
        val keys = "unix:dev,ino,size,lastModifiedTime,ctime,isRegularFile"
        val before = Files.readAttributes(path, keys)
        val size = before["size"] as Long
        require(before["isRegularFile"] == true && size in 1..Replays.MAX_RPY)
        val bytes = ByteArray(size.toInt())
        DataInputStream(file.inputStream()).use {
            it.readFully(bytes)
            check(it.read() == -1)
        }
        check(before == Files.readAttributes(path, keys))
        val digest = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
        return bytes to listOf(before["dev"], before["ino"], size, before["lastModifiedTime"], before["ctime"], digest)
            .joinToString(":")
    }

    fun delete(item: ReplayItem, job: () -> Pair<String?, Boolean>) {
        if (isCurrent(item) && transfers.beginReplay(this)) runTransfer(changesLibrary = true, job)
    }

    private fun runTransfer(changesLibrary: Boolean, job: () -> Pair<String?, Boolean>): Boolean {
        val started = transfers.runReplay(this, changesLibrary, job) { message, failed ->
            mutating = false
            state = state.copy(message = message, failed = failed)
            if (!cleared) refresh()
        }
        if (started) {
            mutating = true
            state = state.copy(busy = true, message = null, failed = false)
        }
        return started
    }

    override fun onCleared() {
        cleared = true
        transfers.cancelRestore(this)
        transfers.cancelReplay(this)
    }

    fun failure(message: String) {
        state = state.copy(message = message, failed = true)
    }

    private fun pump() {
        if (paused || mutating || loading || !pending) return
        state = state.copy(busy = true)
        loading = true
        viewModelScope.launch {
            while (!paused && !mutating && pending) {
                pending = false
                val requested = revision
                val version = transfers.replayVersion
                val byScore = state.byScore
                val source = read
                val list = withContext(Dispatchers.IO) { runCatching { source(byScore) } }
                if (requested == revision && version == transfers.replayVersion && !paused && !mutating) {
                    listedVersion = version
                    state = state.copy(
                        items = list.getOrNull() ?: state.items,
                        listRevision = requested,
                        listError = list.exceptionOrNull()?.let { it.message ?: it.toString() },
                    )
                }
            }
            loading = false
            if (!mutating) state = state.copy(busy = false)
        }
    }
}

val LocalReplays = compositionLocalOf { ReplayState() }

// The bridge's "list" reply; throws on {"error"}.
fun parseReplayList(s: String): List<ReplayItem> {
    val o = JSONObject(s)
    if (o.has("error")) error(o.getString("error"))
    val a = o.getJSONArray("replays")
    return (0 until a.length()).map { i ->
        val r = a.getJSONObject(i)
        if (r.has("error")) {
            ReplayItem(r.getString("file"), r.getString("path"), error = r.getString("error"))
        } else {
            ReplayItem(
                file = r.getString("file"),
                path = r.getString("path"),
                shot = r.getString("shot"),
                rank = r.getString("rank"),
                stage = r.getString("stage"),
                score = r.getLong("score"),
                date = r.getString("date"),
                name = r.getString("name"),
                slowdown = r.getDouble("slowdown"),
                practice = r.getBoolean("practice"),
            )
        }
    }
}

@Composable
fun ReplaysActions(act: LauncherActions) {
    val st = LocalReplays.current
    var menu by remember { mutableStateOf(false) }
    val restoring = LocalSaves.current.restoring
    TextButton(onClick = { act.replaySort(!st.byScore) }) {
        Text(str(if (st.byScore) R.string.replays_sort_score else R.string.replays_sort_date), maxLines = 1, softWrap = false)
    }
    Box {
        IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, str(R.string.more)) }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(text = { Text(str(R.string.replays_import)) }, enabled = st.canImport && !restoring, onClick = { menu = false; act.replayImport() })
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ReplaysScreen(rows: List<Setting>, act: LauncherActions) {
    val st = LocalReplays.current
    var confirm by remember { mutableStateOf<ReplayItem?>(null, referentialEqualityPolicy()) }
    var details by remember { mutableStateOf<ReplayItem?>(null) }
    val items = st.items.orEmpty()
    if (st.items != null && items.isEmpty() && !st.busy && st.message == null && st.listError == null) {
        Box(Modifier.fillMaxSize().padding(32.dp), contentAlignment = Alignment.Center) {
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(str(R.string.replays_none), style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center)
                Text(str(R.string.replays_import_summary), style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                Button(onClick = act::replayImport, enabled = st.canImport && !LocalSaves.current.restoring) { Text(str(R.string.replays_import), maxLines = 1, softWrap = false) }
            }
        }
    } else {
        BoxWithConstraints {
            val inline = maxWidth >= 600.dp
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (st.busy || st.items == null && st.listError == null) item(key = "busy") { LinearProgressIndicator(Modifier.fillMaxWidth()) }
                st.message?.let { m ->
                    item(key = "msg") {
                        Text(m, style = MaterialTheme.typography.bodyMedium,
                            color = if (st.failed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.fillMaxWidth())
                    }
                }
                st.listError?.let { message ->
                    item(key = "list_error") { Text(message, color = MaterialTheme.colorScheme.error) }
                }
                items(items, key = { it.file }) { r ->
                    key(st.listRevision) {
                        ReplayCard(r, rows, act, inline, details = { details = r }, delete = { confirm = r })
                    }
                }
            }
        }
    }
    details?.let { r ->
        AlertDialog(
            onDismissRequest = { details = null },
            title = { Text(str(R.string.last_failed_details)) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(r.file)
                    if (r.error != null) {
                        Text(r.error)
                    } else {
                        Text(str(R.string.replays_player, r.name.ifEmpty { "—" }))
                        Text(str(R.string.replays_slowdown, r.slowdown))
                    }
                }
            },
            confirmButton = { TextButton(onClick = { details = null }) { Text(str(R.string.ok)) } },
        )
    }
    confirm?.let { r ->
        AlertDialog(
            onDismissRequest = { confirm = null },
            text = { Text(str(R.string.replays_delete_confirm, r.file)) },
            confirmButton = {
                TextButton(enabled = st.canUseCards && items.any { it === r } && !LocalSaves.current.restoring,
                    onClick = { confirm = null; act.replayDelete(r) }) {
                    Text(str(R.string.replays_delete), color = MaterialTheme.colorScheme.error, maxLines = 1)
                }
            },
            dismissButton = { TextButton(onClick = { confirm = null }) { Text(str(R.string.cancel), maxLines = 1) } },
        )
    }
}

@Composable
private fun ReplayMenu(r: ReplayItem, act: LauncherActions, details: () -> Unit, delete: () -> Unit) {
    val enabled = LocalReplays.current.canUseCards && !LocalSaves.current.restoring
    var menu by remember { mutableStateOf(false) }
    Box {
        IconButton(onClick = { menu = true }) { Icon(Icons.Default.MoreVert, str(R.string.more)) }
        DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(text = { Text(str(R.string.last_failed_details)) }, onClick = { menu = false; details() })
            if (r.error == null) {
                DropdownMenuItem(text = { Text(str(R.string.replays_export)) }, enabled = enabled, onClick = { menu = false; act.replayExport(r) })
                DropdownMenuItem(text = { Text(str(R.string.replays_share)) }, enabled = enabled, onClick = { menu = false; act.replayShare(r) })
            }
            DropdownMenuItem(text = { Text(str(R.string.replays_delete)) }, enabled = enabled, onClick = { menu = false; delete() })
        }
    }
}

// Title = team and difficulty, score on the right; narrow windows put Watch on its own row.
@Composable
private fun ReplayCard(r: ReplayItem, rows: List<Setting>, act: LauncherActions, inline: Boolean, details: () -> Unit, delete: () -> Unit) {
    val lang = LocalLang.current
    val res = LocalStrings.current
    fun word(key: String, v: String) = rows.firstOrNull { it.e.key == key }?.e?.display(v, lang, res) ?: v
    val c = MaterialTheme.colorScheme
    val score = NumberFormat.getIntegerInstance(java.util.Locale.US).format(r.score)
    val watch: @Composable () -> Unit = {
        Button(onClick = { act.replayWatch(r) }, enabled = LocalReplays.current.canUseCards && !LocalSaves.current.restoring) {
            Icon(Icons.Default.PlayArrow, null)
            Spacer(Modifier.width(4.dp))
            Text(str(R.string.replays_watch), maxLines = 1, softWrap = false)
        }
    }
    Column(Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(c.surfaceContainer).padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(end = 8.dp)) {
                if (r.error != null) {
                    Text(str(R.string.replays_damaged), style = MaterialTheme.typography.titleMedium, color = c.error)
                } else {
                    val practice = if (r.practice) " · " + str(R.string.replays_practice) else ""
                    Text("${word("player", r.shot)} · ${word("rank", r.rank)}$practice", style = MaterialTheme.typography.titleMedium)
                    Text("${word("stage", r.stage)} · ${r.date}", style = MaterialTheme.typography.bodyMedium, color = c.onSurfaceVariant)
                }
                Text(r.file, style = MaterialTheme.typography.bodySmall, color = c.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            }
            if (r.error == null) {
                Text(score, style = MaterialTheme.typography.titleMedium.copy(fontFeatureSettings = "tnum"), maxLines = 1, softWrap = false,
                    modifier = Modifier.padding(end = 8.dp))
                if (inline) watch()
            }
            if (inline || r.error != null) ReplayMenu(r, act, details, delete)
        }
        if (!inline && r.error == null) {
            Row(Modifier.fillMaxWidth().padding(top = 4.dp), horizontalArrangement = Arrangement.End, verticalAlignment = Alignment.CenterVertically) {
                watch()
                ReplayMenu(r, act, details, delete)
            }
        }
    }
}

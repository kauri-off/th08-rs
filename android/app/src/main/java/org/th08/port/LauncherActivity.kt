//! Android launcher activity: the Compose screen of LauncherUi.kt built from the settings table, Play starts
// the Rust NativeActivity in the ":game" process. Player rows are saved to port.cfg on change (as the egui launcher's
// `Model::changes`) when the table marks them `persist`; the other rows go to launch.cfg for the next start only.
// Texts follow the `language` row.
package org.th08.port

import android.app.ActivityManager
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.provider.Settings
import android.util.Log
import android.provider.OpenableColumns
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.compose.runtime.LaunchedEffect
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.io.IOException

private const val ONCE_KEYS = "once_keys"
private const val ONCE_VALUES = "once_values"
private const val RESTORE_SETTINGS = "restore_settings"
private const val SAVE_EXPORT_PATH = "save_export_path"
private const val REPLAY_PICKER = "replay_picker"
private const val REPLAY_SORT = "replay_sort"

class LauncherActivity : ComponentActivity(), LauncherActions {
    private val cfgFile get() = File(filesDir, "port.cfg")

    private lateinit var schema: Schema
    private lateinit var rows: List<Setting>
    private val devKeys by lazy { schema.entries.filter { it.developer }.map { it.key } }
    private var data by mutableStateOf<GameData>(GameData.Missing)
    private val importer = GameImporter(this)
    private var picking: Setting? = null
    private var packs by mutableStateOf(PackState())
    private var savesGameRunning by mutableStateOf(false)
    private var exportDoc: (String) -> Unit = {}
    private var importTranslationDoc: () -> Unit = {}
    private var importDoc: () -> Unit = {}
    private lateinit var replayLibrary: ReplayLibrary
    private var exportReplayDoc: (String) -> Unit = {}
    private var importReplayDocs: () -> Unit = {}
    private var saveExportPath: String? = null
    private val lastErrorFile get() = File(filesDir, "last_error.txt")
    private var lastError by mutableStateOf<String?>(null)
    private var update by mutableStateOf<UpdateInfo?>(null)
    private var statsFiles by mutableStateOf(StatsFiles())
    private var contentFiles by mutableStateOf<List<FileStamp>>(emptyList())
    private var contentRevision by mutableIntStateOf(0)
    private var packRevision by mutableIntStateOf(0)
    private var packCommand = 0
    private var seenReplayCommit by mutableIntStateOf(0)
    private var seenSaveCommit by mutableIntStateOf(0)
    private var seenSettingsCommit = 0

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        schema = Schema.load(this)
        val cfg = PortCfg.read(cfgFile)
        // Developer rows always start at their default: the game ignores them in port.cfg.
        rows = schema.entries.filter { it.android }.map { e ->
            val saved = cfg[e.key]?.takeUnless { e.developer }?.let { norm(e.kind, it) }?.takeIf { it.isNotEmpty() }
            Setting(e, saved ?: e.default)
        }
        // After process death the next-start-only rows come back from the saved state.
        savedInstanceState?.getStringArray(ONCE_KEYS)?.zip(savedInstanceState.getStringArray(ONCE_VALUES).orEmpty())
            ?.forEach { (k, v) -> rows.firstOrNull { it.e.key == k }?.value = v }
        saveExportPath = savedInstanceState?.getString(SAVE_EXPORT_PATH)
        replayLibrary = ViewModelProvider(this)[ReplayLibrary::class.java]
        if (lastNonConfigurationInstance == null && savedInstanceState?.containsKey(RESTORE_SETTINGS) == true) {
            saveTransfers.beginRestore(savedInstanceState.getBoolean(RESTORE_SETTINGS), replayLibrary)
        }
        if (lastNonConfigurationInstance == null) {
            savedInstanceState?.getBundle(REPLAY_PICKER)?.let { replayLibrary.restorePicker(it, replayDir) }
        }
        val replayDir = replayDir.path
        replayLibrary.source { byScore ->
            val req = JSONObject().put("op", "list").put("dir", replayDir).put("sort", if (byScore) "score" else "date")
            parseReplayList(Replays.call(req.toString()))
        }
        replayLibrary.pause(saveTransfers.state.restoring)
        replayLibrary.sort(savedInstanceState?.getBoolean(REPLAY_SORT) ?: false)
        seenSaveCommit = saveTransfers.commit
        seenReplayCommit = saveTransfers.replayCommit
        seenSettingsCommit = saveTransfers.settingsCommit
        Thread {
            val failed = runCatching { copyBundledPacks() }.onFailure { Log.e("th08", "bundled packs: $it") }
                .getOrDefault(emptyList())
            runOnUiThread {
                packCall("status")
                failed.firstOrNull()?.let { (id, e) -> packs = packs.copy(outcome = PackOutcome.Failed(id, copyError(e))) }
            }
        }.start()
        AppUpdate.onStart(this)
        checkUpdate()
        // A job started before a configuration change keeps running in this process.
        importer.poll()
        setContent {
            Th08Theme {
                LifecycleResumeEffect(Unit) {
                    recheck()
                    savesGameRunning = gameRunning()
                    statsFiles = StatsFiles.read(filesDir)
                    lastError = runCatching { lastErrorFile.readText() }.getOrNull()?.takeIf { it.isNotBlank() }
                    replayLibrary.resume()
                    onPauseOrDispose { }
                }
                val exp = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
                    val path = saveExportPath
                    saveExportPath = null
                    if (uri != null) exportTo(uri, path?.let(::File))
                }
                val imp = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
                    finishRestorePicker(uri)
                }
                exportDoc = { name -> exp.launch(name) }
                val rpyExp = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/octet-stream")) { uri ->
                    finishReplayExport(uri)
                }
                val rpyImp = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
                    replayLibrary.finishImport(
                        uris.isNotEmpty(), replayStrings().getString(R.string.replays_import_conflict),
                    ) { readReplayDocs(uris) }
                }
                exportReplayDoc = { name -> rpyExp.launch(name) }
                importReplayDocs = { rpyImp.launch(arrayOf("application/octet-stream", "*/*")) }
                importDoc = { imp.launch(arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream")) }
                val translation = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
                    if (uri != null) importTranslation(uri)
                }
                importTranslationDoc = { translation.launch(arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream")) }
                val saveState = saveTransfers.state
                val saveCommit = saveTransfers.commit
                val replayCommit = saveTransfers.replayCommit
                LaunchedEffect(saveState.restoring, saveCommit, replayCommit) { syncSaves() }
                // Poll the Rust job while one runs.
                LaunchedEffect(packs.busy) {
                    while (packs.busy != null) {
                        delay(250)
                        val busy = packs.busy ?: break
                        val command = packCommand
                        val req = request("status")
                        val polled = withContext(Dispatchers.Default) { runCatching { PackState.parse(Packs.call(req)) } }
                            .getOrElse { packs.copy(busy = null, outcome = PackOutcome.Failed(busy, it.message ?: it.toString())) }
                        if (command != packCommand) continue
                        if (polled.busy == null && polled.outcome is PackOutcome.Installed) packRevision++
                        packs = polled
                    }
                }
                LaunchedEffect(importer.state.busy) {
                    if (!importer.state.busy) return@LaunchedEffect
                    while (importer.state.busy) {
                        delay(250)
                        importer.state = withContext(Dispatchers.Default) { importer.pollState() }
                    }
                    importer.logOutcome()
                    if (importer.state.outcome is ImportOutcome.Done) contentRevision++
                    recheck()
                }
                val pickGame = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
                    importer.start(uris)
                }
                openGamePicker = { pickGame.launch(arrayOf("*/*")) }
                val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
                    val r = picking ?: return@rememberLauncherForActivityResult
                    picking = null
                    if (!r.e.persist || settingsWritable()) uri?.let { copyPicked(it) }?.let { change(r, it.path) }
                }
                pickFile = { r -> picking = r; pick.launch(arrayOf("*/*")) }
                val allow = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {
                    AppUpdate.permissionResult(this)
                }
                openInstallSettings = {
                    allow.launch(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:$packageName")))
                }
                // The `language` row picks the texts and switches the screen live; the game reads the same value from
                // port.cfg (auto: its own Locale.getDefault(), i18n.rs `os_locale`).
                val lang = currentLang()
                val res = remember(lang, LocalConfiguration.current) { localized(this, lang) }
                CompositionLocalProvider(LocalLang provides lang, LocalStrings provides res, LocalPacks provides packs,
                    LocalSaves provides saveState.copy(gameRunning = savesGameRunning,
                        restoring = saveState.restoring || saveCommit != seenSaveCommit),
                    LocalReplays provides replayLibrary.state.copy(
                        transferInProgress = saveState.replayTransfer || replayCommit != seenReplayCommit),
                    LocalImport provides importer.state, LocalLastError provides lastError,
                    LocalUpdate provides UpdateUi(update, AppUpdate.step, inAppUpdate),
                    LocalStatsInputs provides StatsInputs(statsFiles, seenSaveCommit, contentFiles, contentRevision, packs.installed, packRevision),
                    LocalGroupTitle provides { id, l -> schema.groups.firstOrNull { it.id == id }?.title(l) ?: id }) {
                    LauncherScreen(schema.groups, rows, data, this)
                }
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        val once = rows.filter { !it.e.persist }
        outState.putStringArray(ONCE_KEYS, once.map { it.e.key }.toTypedArray())
        outState.putStringArray(ONCE_VALUES, once.map { it.value }.toTypedArray())
        if (saveTransfers.ownsRestore(replayLibrary)) {
            saveTransfers.pendingSettings?.let { outState.putBoolean(RESTORE_SETTINGS, it) }
        }
        outState.putString(SAVE_EXPORT_PATH, saveExportPath)
        replayLibrary.savePicker()?.let { outState.putBundle(REPLAY_PICKER, it) }
        outState.putBoolean(REPLAY_SORT, replayLibrary.state.byScore)
    }

    private var pickFile: (Setting) -> Unit = {}
    private var openGamePicker: () -> Unit = {}
    private var openInstallSettings: () -> Unit = {}
    private val inAppUpdate get() = inAppUpdateAllowed(BuildConfig.CHANNEL, File(filesDir, "update_test.json").isFile)

    // As android_main: imported files, then bundled assets, then the old <external files>/game (adb push target).
    private fun checkData(): GameData {
        val game = importDir(this)
        if (hasFile(game, "th08.pak", "th08.dat")) return GameData.Imported(game, hasFile(game, "thbgm.pak", "thbgm.dat"))
        if (assets.list("")?.any { it == "th08.pak" || it == "th08.dat" } == true) return GameData.Bundled
        val old = getExternalFilesDir(null)?.let { File(it, "game") }
        if (old != null && hasFile(old, "th08.pak", "th08.dat")) return GameData.Folder(old)
        return GameData.Missing
    }

    // A picked document copied to filesDir/picked/<name>, a path the native game can open.
    private fun copyPicked(uri: Uri): File? = runCatching {
        val name = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }?.replace('/', '_') ?: "picked.rpy"
        val out = File(File(filesDir, "picked").also { it.mkdirs() }, name)
        contentResolver.openInputStream(uri)!!.use { i -> out.outputStream().use { i.copyTo(it) } }
        out
    }.getOrNull()

    private fun gameRunning(): Boolean = (getSystemService(ACTIVITY_SERVICE) as ActivityManager)
        .runningAppProcesses.orEmpty().any { it.processName == "$packageName:game" }

    private fun saveRequest(op: String, zip: File, extra: (JSONObject) -> Unit = {}): String = JSONObject().apply {
        put("op", op)
        put("config", filesDir.path)
        put("zip", zip.path)
        extra(this)
    }.toString()

    override fun saveExport() {
        if (saveTransfers.state.busy || saveTransfers.state.restoring || saveExportPath != null) return
        if (gameRunning()) return run { savesGameRunning = true }
        val name = runCatching { JSONObject(Saves.call(saveRequest("name", cacheDir))).getString("name") }
            .getOrDefault("th08-saves.zip")
        exportDoc(name)
    }

    override fun saveExportRecovery() {
        if (saveTransfers.state.busy || saveTransfers.state.restoring || saveExportPath != null) return
        val path = saveTransfers.state.recoveryBackup ?: return
        saveExportPath = path
        runCatching { exportDoc(File(path).name) }.onFailure {
            saveExportPath = null
            saveTransfers.failExport(it.message ?: it.toString())
        }
    }

    override fun saveImport(portCfg: Boolean) {
        if (saveExportPath != null) return
        if (gameRunning()) return run { savesGameRunning = true }
        if (!saveTransfers.beginRestore(portCfg, replayLibrary)) return
        replayLibrary.pause(true)
        runCatching(importDoc).onFailure {
            saveTransfers.failRestore(it.message ?: it.toString(), replayLibrary)
            syncSaves()
        }
    }

    private fun finishRestorePicker(uri: Uri?) {
        if (!saveTransfers.ownsRestore(replayLibrary)) return
        if (uri != null) savesGameRunning = gameRunning()
        if (uri == null || savesGameRunning) saveTransfers.cancelRestore(replayLibrary)
        else saveTransfers.restore(replayLibrary) { cfg -> importFrom(uri, cfg) }
        syncSaves()
    }

    private fun syncSaves() {
        if (seenSettingsCommit != saveTransfers.settingsCommit) {
            seenSettingsCommit = saveTransfers.settingsCommit
            reloadPortCfg()
        }
        val saved = seenSaveCommit != saveTransfers.commit
        if (saved) {
            seenSaveCommit = saveTransfers.commit
            statsFiles = StatsFiles.read(filesDir)
        }
        if (saved || seenReplayCommit != saveTransfers.replayCommit) {
            seenReplayCommit = saveTransfers.replayCommit
            replayLibrary.refresh()
        }
        replayLibrary.pause(saveTransfers.state.restoring)
    }

    private fun exportTo(uri: Uri, backup: File?) = saveTransfers.export {
        if (backup != null) {
            copyToDocument(backup, uri)
            return@export SaveOutcome.RecoveryExported
        }
        val tmp = File(cacheDir, "saves-export.zip")
        try {
            val out = parseSaveReply(Saves.call(saveRequest("export", tmp)), export = true)
            if (out is SaveOutcome.Exported) {
                copyToDocument(tmp, uri)
            }
            out
        } finally {
            tmp.delete()
        }
    }

    private fun importFrom(uri: Uri, cfg: Boolean): SaveOutcome {
        val tmp = File(cacheDir, "saves-import.zip")
        try {
            contentResolver.openInputStream(uri)!!.use { i ->
                tmp.outputStream().use { o ->
                    val buf = ByteArray(1 shl 16)
                    var total = 0L
                    while (true) {
                        val n = i.read(buf)
                        if (n < 0) break
                        total += n
                        if (total > Saves.MAX_ZIP) return SaveOutcome.Failed(false, "larger than 256 MiB")
                        o.write(buf, 0, n)
                    }
                }
            }
            return parseSaveReply(Saves.call(saveRequest("import", tmp) { it.put("port_cfg", cfg) }), export = false)
        } finally {
            tmp.delete()
        }
    }

    // Persisted player rows take the values of a port.cfg just imported.
    private fun reloadPortCfg() {
        val cfg = PortCfg.read(cfgFile)
        rows.filter { it.e.persist && !it.e.developer }.forEach { r ->
            r.value = cfg[r.e.key]?.let { norm(r.e.kind, it) }?.takeIf { it.isNotEmpty() } ?: r.e.default
        }
    }

    override fun change(r: Setting, v: String) {
        if (r.e.persist && !settingsWritable()) return
        applyChange(r, v)
    }

    private fun applyChange(r: Setting, v: String) {
        r.value = v
        if (!r.e.persist || !r.ok()) return
        runCatching {
            PortCfg.write(cfgFile, r.e.key, v.takeIf { it.isNotEmpty() && it != r.e.default }, devKeys)
        }.onFailure { Log.e("th08", "port.cfg not saved: $it") }
    }

    private fun settingsWritable(): Boolean {
        if (saveTransfers.state.restoring) return false
        syncSaves()
        return true
    }

    override fun reset() {
        if (!settingsWritable()) return
        rows.forEach { applyChange(it, it.e.default) }
    }

    override fun recheck() {
        data = checkData()
        contentFiles = data.folder()?.let { dir ->
            dir.listFiles().orEmpty().filter { it.name.equals("th08.pak", true) || it.name.equals("th08.dat", true) }
                .sortedBy { it.name }.map(::fileStamp)
        }.orEmpty()
    }

    override fun pick(r: Setting) {
        if (!r.e.persist || settingsWritable()) pickFile(r)
    }

    override fun importGame() = openGamePicker()

    override fun cancelImport() = importer.cancel()

    // remove_dir_all of ~75 MB: off the UI thread.
    override fun removeGame() {
        Thread {
            val st = importer.removeState()
            runOnUiThread {
                importer.state = st
                contentRevision++
                recheck()
        contentFiles = data.folder()?.let { dir ->
            dir.listFiles().orEmpty().filter { it.name.equals("th08.pak", true) || it.name.equals("th08.dat", true) }
                .sortedBy { it.name }.map(::fileStamp)
        }.orEmpty()
            }
        }.start()
    }

    private fun request(op: String, code: String = ""): String = JSONObject().apply {
        put("op", op)
        put("config", filesDir.path)
        put("code", code)
        data.folder()?.let { put("dir", it.path) }
    }.toString()

    private fun packCall(op: String, code: String = "", extra: (JSONObject) -> Unit = {}) {
        val req = JSONObject(request(op, code)).also(extra).toString()
        packCommand++
        packs = runCatching { PackState.parse(Packs.call(req)) }
            .getOrElse { packs.copy(busy = null, outcome = PackOutcome.Failed(code, it.message ?: it.toString())) }
        if (packs.busy == null && op in listOf("import", "install") && packs.outcome is PackOutcome.Installed) packRevision++
    }

    override fun packList() = packCall("list")

    override fun packRemove(code: String) {
        packCall("remove", code)
        if (packs.outcome is PackOutcome.Removed) packRevision++
    }

    override fun packImport() = importTranslationDoc()

    private fun importTranslation(uri: Uri) {
        lifecycleScope.launch {
            var picked: ParcelFileDescriptor? = null
            try {
                withContext(Dispatchers.IO) {
                    picked = contentResolver.openFileDescriptor(uri, "r") ?: throw IOException("Cannot open ZIP")
                }
                if (packs.busy == null) startPack("import", "ZIP", requireNotNull(picked))
            } catch (e: IOException) {
                packs = packs.copy(outcome = PackOutcome.Failed("ZIP", e.message ?: e.toString()))
            } catch (e: SecurityException) {
                packs = packs.copy(outcome = PackOutcome.Failed("ZIP", e.message ?: e.toString()))
            } finally {
                picked?.close()
            }
        }
    }

    override fun packInstall(code: String) = startPack("install", code)

    private fun startPack(op: String, code: String, zip: ParcelFileDescriptor? = null) {
        val asset = listOf("th08.pak", "th08.dat").firstOrNull { n -> assets.list("")?.contains(n) == true }
        val afd = asset?.let { runCatching { assets.openFd(it) }.getOrNull() }
        afd.use {
            packCall(op, code) { r ->
                if (afd != null) {
                    r.put("fd", afd.parcelFileDescriptor.dup().detachFd())
                    r.put("off", afd.startOffset)
                    r.put("len", afd.length)
                    r.put("name", asset)
                }
                if (zip != null) r.put("zip_fd", zip.detachFd())
            }
        }
    }

    // assets/packs/lang_xx of a personal build into filesDir/packs: once per pack id, then again only when the APK's
    // copy is newer than the installed one (`packNewer`). The `.bundled` marker lists the ids copied once, so a pack the
    // user removed stays removed until they install it again.
    // Returns the packs whose copy failed; their partial copy is deleted.
    private fun copyBundledPacks(): List<Pair<String, Throwable>> {
        val failed = mutableListOf<Pair<String, Throwable>>()
        val ids = assets.list("packs") ?: return failed
        val dst = File(filesDir, "packs").also { it.mkdirs() }
        val marker = File(dst, ".bundled")
        val seen = runCatching { marker.readLines() }.getOrDefault(emptyList())
            .mapNotNull { it.trim().substringBefore(' ').takeIf(String::isNotEmpty) }.toMutableSet()
        for (id in ids) {
            val toml = runCatching { assets.open("packs/$id/pack.toml").bufferedReader().use { it.readText() } }
                .getOrNull() ?: continue
            val out = File(dst, id)
            val have = runCatching { File(out, "pack.toml").readText() }.getOrNull()
            val copy = when {
                have != null -> packNewer(toml, have)
                else -> id !in seen
            }
            if (copy) {
                // A failed copy (full disk) leaves the id unseen, so the next start repairs it.
                val r = runCatching { out.deleteRecursively(); copyAssetDir("packs/$id", out) }
                val e = r.exceptionOrNull()
                if (e != null) {
                    Log.e("th08", "bundled pack $id not copied: $e")
                    // A half-copied pack would pass as installed (its pack.toml may be there): remove it.
                    out.deleteRecursively()
                    failed.add(id to e)
                    continue
                }
            }
            seen.add(id)
        }
        if (marker.readLinesOrNull() != seen.sorted()) {
            runCatching { PortCfg.writeAtomic(marker, seen.sorted().joinToString("\n", postfix = "\n")) }
                .onFailure { Log.e("th08", "pack marker not saved: $it") }
        }
        return failed
    }

    private fun copyError(e: Throwable): String {
        val m = e.message ?: e.toString()
        return if ("ENOSPC" in m || "No space" in m) getString(R.string.import_no_space) else m
    }

    private fun File.readLinesOrNull(): List<String>? = runCatching { readLines().filter(String::isNotBlank) }.getOrNull()

    private fun copyAssetDir(path: String, out: File) {
        val children = assets.list(path).orEmpty()
        if (children.isEmpty()) {
            out.parentFile?.mkdirs()
            assets.open(path).use { i -> out.outputStream().use { i.copyTo(it) } }
            return
        }
        children.forEach { copyAssetDir("$path/$it", File(out, it)) }
    }

    // Once per launcher start, off the UI thread; silent when off, offline or nothing newer.
    private fun checkUpdate() {
        if (rows.firstOrNull { it.e.key == "update_check" }?.value == "off") return
        val req = JSONObject().put("config", filesDir.path).toString()
        Thread {
            val info = runCatching { parseUpdateReply(UpdateCheck.call(req)) }.getOrNull()
            if (info != null) runOnUiThread { update = info }
        }.start()
    }

    override fun openUrl(url: String) {
        runCatching { startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
            .onFailure { Log.w("th08", "cannot open $url: $it") }
    }

    // Launcher only, never with the game process alive: the install replaces the app and ends its processes.
    override fun updateStart() {
        val u = update ?: return
        if (!inAppUpdate) return
        if (gameRunning()) return run { AppUpdate.fail(R.string.update_game_running) }
        AppUpdate.start(this, u, https = BuildConfig.CHANNEL == "release")
    }

    override fun updateCancel() = AppUpdate.cancel(this)

    override fun updatePermission() = openInstallSettings()

    override fun updateDismiss() = AppUpdate.dismiss()

    override fun shareError() {
        val text = lastError ?: return
        val send = Intent(Intent.ACTION_SEND).apply {
            type = "text/plain"
            putExtra(Intent.EXTRA_SUBJECT, localized(this@LauncherActivity, currentLang()).getString(R.string.last_failed_subject))
            putExtra(Intent.EXTRA_TEXT, text)
        }
        startActivity(Intent.createChooser(send, null))
    }

    override fun dismissError() {
        lastErrorFile.delete()
        lastError = null
    }

    private fun currentLang() = resolveLang(rows.firstOrNull { it.e.key == "language" }?.value ?: "auto")

    override fun play() = start(emptyList())

    // `extra` replaces the rows of the same key for this start only.
    private fun start(extra: List<Pair<String, String>>) {
        if (saveTransfers.state.restoring) return
        syncSaves()
        dismissError()
        if (AppUpdate.busy || AppUpdate.step == UpdateStep.NeedPermission) AppUpdate.cancel(this)
        val keys = extra.map { it.first }.toSet()
        val once = rows
            .filter { !it.e.persist && it.value != it.initial && it.value.isNotEmpty() && it.ok() && it.e.key !in keys }
            .map { it.e.key to it.value } + extra
        PortCfg.writeLaunch(File(filesDir, "launch.cfg"), once)
        startActivity(Intent(this, GameActivity::class.java))
    }

    // The game's save dir on Android is filesDir (lib.rs `android_main`).
    private val replayDir get() = File(filesDir, "replay")

    private fun replayRequest(op: String, extra: (JSONObject) -> Unit = {}): String = JSONObject().apply {
        put("op", op)
        put("dir", replayDir.path)
        extra(this)
    }.toString()

    private fun replayStrings() = localized(this, currentLang())

    override fun replaySort(byScore: Boolean) = replayLibrary.sort(byScore)

    private fun canUseReplay(r: ReplayItem) =
        !saveTransfers.state.restoring && !saveTransfers.state.replayTransfer && replayLibrary.isCurrent(r)

    override fun replayImport() {
        if (!replayLibrary.beginImport()) return
        runCatching(importReplayDocs).onFailure {
            replayLibrary.cancelPicker()
            replayLibrary.failure(it.message ?: it.toString())
        }
    }

    override fun replayWatch(r: ReplayItem) {
        if (r.error == null && canUseReplay(r)) start(listOf("replay" to r.path))
    }

    override fun replayExport(r: ReplayItem) {
        if (r.error != null || !replayLibrary.beginExport(r)) return
        runCatching { exportReplayDoc(r.file) }.onFailure {
            replayLibrary.cancelPicker()
            replayLibrary.failure(it.message ?: it.toString())
        }
    }

    private fun copyToDocument(source: File, uri: Uri) {
        source.inputStream().use { input ->
            checkNotNull(contentResolver.openOutputStream(uri, "wt")).use { input.copyTo(it) }
        }
    }

    private fun finishReplayExport(uri: Uri?) {
        val res = replayStrings()
        replayLibrary.finishExport(res.getString(R.string.replays_export_conflict), if (uri == null) null else { input ->
            runCatching {
                checkNotNull(contentResolver.openOutputStream(uri, "wt")).use { input.copyTo(it) }
            }.fold(
                { res.getString(R.string.replays_exported) to false },
                { res.getString(R.string.replays_export_failed, it.message ?: it.toString()) to true },
            )
        })
    }

    // Through a copy in cache/share, which the FileProvider serves read-only to the picked app.
    override fun replayShare(r: ReplayItem) {
        if (r.error != null || !canUseReplay(r)) return
        runCatching {
            val dir = File(cacheDir, "share").also { it.mkdirs() }
            dir.listFiles()?.forEach { it.delete() }
            val out = File(dir, r.file)
            File(r.path).copyTo(out, overwrite = true)
            val uri = androidx.core.content.FileProvider.getUriForFile(this, "$packageName.files", out)
            val send = Intent(Intent.ACTION_SEND).apply {
                type = "application/octet-stream"
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            startActivity(Intent.createChooser(send, null))
        }.onFailure {
            replayLibrary.failure(replayStrings().getString(R.string.replays_export_failed, it.message ?: it.toString()))
        }
    }

    override fun replayDelete(r: ReplayItem) {
        replayLibrary.delete(r) {
            val res = replayStrings()
            val o = JSONObject(Replays.call(replayRequest("delete") { it.put("file", r.file) }))
            if (o.has("error")) o.getString("error") to true else res.getString(R.string.replays_deleted, r.file) to false
        }
    }

    // Each document goes through a cache copy (at most `Replays.MAX_RPY` bytes), then is validated and copied in.
    private fun readReplayDocs(uris: List<Uri>): Pair<String, Boolean> {
        val res = replayStrings()
        var ok = 0
        val errs = mutableListOf<String>()
        val tmp = File(cacheDir, "replay-import.rpy")
        for (uri in uris) {
            val name = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                if (it.moveToFirst()) it.getString(0) else null
            } ?: "replay.rpy"
            val err = try {
                contentResolver.openInputStream(uri)!!.use { i ->
                    tmp.outputStream().use { o ->
                        val buf = ByteArray(1 shl 16)
                        var total = 0L
                        while (true) {
                            val n = i.read(buf)
                            if (n < 0) break
                            total += n
                            if (total > Replays.MAX_RPY) throw java.io.IOException("larger than 16 MiB")
                            o.write(buf, 0, n)
                        }
                    }
                }
                val o = JSONObject(Replays.call(replayRequest("import") { it.put("src", tmp.path); it.put("name", name) }))
                if (o.has("error")) o.getString("error") else null
            } catch (e: Exception) {
                e.message ?: e.toString()
            } finally {
                tmp.delete()
            }
            if (err == null) ok++ else errs.add(res.getString(R.string.replays_import_failed, name, err))
        }
        val done = res.getQuantityString(R.plurals.replays_imported, ok, ok)
        return (listOf(done) + errs).joinToString("\n") to errs.isNotEmpty()
    }
}

// Dynamic colour (Android 12+) following the system light / dark mode.
@Composable
fun Th08Theme(dark: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    val ctx = LocalContext.current
    val colors = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> if (dark) dynamicDarkColorScheme(ctx) else dynamicLightColorScheme(ctx)
        dark -> darkColorScheme()
        else -> lightColorScheme()
    }
    MaterialExpressiveTheme(colorScheme = colors, typography = launcherTypography, content = content)
}

private val launcherTypography = Typography().let {
    Typography(
        headlineLargeEmphasized = it.headlineLarge.copy(fontWeight = FontWeight.SemiBold),
        titleLargeEmphasized = it.titleLarge.copy(fontWeight = FontWeight.Medium),
    )
}

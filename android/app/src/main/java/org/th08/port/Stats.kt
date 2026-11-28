//! Stats screen: play statistics and the score.dat viewer from the Rust bridge (libth08, stats.rs `bridge`).
package org.th08.port

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ScrollableTabRow
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.intl.LocaleList
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.text.NumberFormat
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

object Stats {
    init {
        System.loadLibrary("th08")
    }

    @JvmStatic
    external fun call(request: String): String
}

internal data class FileStamp(val path: String, val size: Long, val modified: Long)

internal fun fileStamp(file: File) = FileStamp(file.path, file.length(), file.lastModified())

internal data class StatsFiles(val log: FileStamp? = null, val scores: FileStamp? = null) {
    companion object {
        fun read(dir: File) = StatsFiles(fileStamp(File(dir, "stats.jsonl")), fileStamp(File(dir, "score.dat")))
    }
}

internal data class StatsInputs(
    val files: StatsFiles = StatsFiles(),
    val saveCommit: Int = 0,
    val contentFiles: List<FileStamp> = emptyList(),
    val contentRevision: Int = 0,
    val packs: List<InstalledPack> = emptyList(),
    val packRevision: Int = 0,
)

internal val LocalStatsInputs = compositionLocalOf { StatsInputs() }

private const val SHOTS = 12

internal fun digits(n: Long): String = NumberFormat.getIntegerInstance(Locale.US).format(n)

internal fun playTime(frames: Long): String {
    val s = frames / 60
    return "%d:%02d:%02d".format(Locale.US, s / 3600, s / 60 % 60, s % 60)
}

private fun JSONArray.objects() = (0 until length()).map { getJSONObject(it) }

internal data class StatsRequest(val dir: File, val game: GameData? = null, val lang: String? = null)

internal val LocalStatsLoader = staticCompositionLocalOf<(suspend (StatsRequest) -> Result<JSONObject>)?> { null }

@Composable
private fun nativeStatsLoader(): suspend (StatsRequest) -> Result<JSONObject> {
    val assets = LocalContext.current.applicationContext.assets
    return remember(assets) {
        { request ->
            withContext(Dispatchers.IO) {
                runCatching {
                    val req = JSONObject().put("dir", request.dir.path)
                    if (request.game == null) {
                        req.put("summary", true)
                    } else {
                        req.put("lang", request.lang)
                        request.game.folder()?.let { req.put("game", it.path) }
                    }
                    val asset = if (request.game == GameData.Bundled) {
                        val names = assets.list("").orEmpty()
                        listOf("th08.pak", "th08.dat").firstOrNull { it in names }
                    } else null
                    val afd = asset?.let { runCatching { assets.openFd(it) }.getOrNull() }
                    val reply = afd?.use {
                        req.put("off", it.startOffset).put("len", it.length).put("pack", asset == "th08.pak")
                        req.put("fd", it.parcelFileDescriptor.fd)
                        Stats.call(req.toString())
                    } ?: Stats.call(req.toString())
                    JSONObject(reply).also { if (it.has("error")) error(it.getString("error")) }
                }
            }
        }
    }
}

@Composable
internal fun rememberStats(request: StatsRequest, revision: Any, enabled: Boolean): Result<JSONObject>? {
    val load = LocalStatsLoader.current ?: nativeStatsLoader()
    var result by remember { mutableStateOf<Result<JSONObject>?>(null) }
    val key = Triple(request, revision, load)
    var loaded by remember { mutableStateOf<Any?>(null) }
    LaunchedEffect(key, enabled) {
        if (!enabled || key == loaded) return@LaunchedEffect
        val reply = load(request)
        coroutineContext.ensureActive()
        val complete = reply.getOrNull()?.has("sd_error") == false
        if (complete || result?.getOrNull()?.has("sd_error") != false) result = reply
        if (complete) loaded = key
    }
    return result
}

private enum class Tab(val label: Int) {
    Overview(R.string.stats_tab_overview),
    Scores(R.string.stats_scores),
    Cards(R.string.stats_tab_cards),
    History(R.string.stats_tab_history),
}

@Composable
fun StatsScreen(rows: List<Setting>, wide: Boolean, r: Result<JSONObject>?) {
    when {
        r == null -> LinearProgressIndicator(Modifier.fillMaxWidth())
        r.isFailure -> Centered(str(R.string.stats_unavailable), null)
        else -> Loaded(r.getOrThrow(), Words(rows), wide)
    }
}

@Composable
private fun Centered(title: String, line: String?) {
    Box(Modifier.fillMaxSize().padding(32.dp), contentAlignment = Alignment.Center) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Icon(StatsIcon, null, Modifier.size(36.dp), tint = MaterialTheme.colorScheme.primary)
            Text(title, style = MaterialTheme.typography.titleLarge, textAlign = TextAlign.Center)
            if (line != null) Text(line, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun Loaded(o: JSONObject, w: Words, wide: Boolean) {
    val st = o.getJSONObject("stats")
    val runs = st.getInt("runs")
    val sd = o.optJSONObject("scoredat")
    val scoreError = o.optString("sd_error").takeIf { it.isNotEmpty() }?.let { str(R.string.stats_score_error, it) }
    if (runs == 0 && sd == null) {
        if (scoreError != null) Centered(str(R.string.stats_unavailable), scoreError)
        else Centered(str(R.string.stats_none_title), str(if (o.getBoolean("on")) R.string.stats_none else R.string.stats_off))
        return
    }
    val tabs = Tab.entries.filter { (it == Tab.Overview) || (it == Tab.History && runs > 0) || (it != Tab.History && sd != null) }
    var tabName by rememberSaveable { mutableStateOf(tabs.first().name) }
    val tab = tabs.firstOrNull { it.name == tabName } ?: tabs.first()
    var shot by rememberSaveable { mutableStateOf(SHOTS) }
    var allCards by rememberSaveable { mutableStateOf(false) }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val available = (maxWidth - 32.dp).coerceAtLeast(0.dp)
        val stages = tableColumns(available, str(R.string.stats_col_deaths), str(R.string.stats_col_bombs))
        val failed = tableColumns(available, str(R.string.stats_col_failed), str(R.string.stats_col_captured))
        val spells = tableColumns(available, str(R.string.stats_mode_story), str(R.string.stats_mode_spell))
        Column(Modifier.fillMaxSize()) {
            ScrollableTabRow(selectedTabIndex = tabs.indexOf(tab), edgePadding = 16.dp) {
                tabs.forEach { t ->
                    Tab(selected = t == tab, onClick = { tabName = t.name },
                        text = { Text(str(t.label), maxLines = 1) })
                }
            }
            key(tab) {
                LazyColumn(Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(bottom = 16.dp)) {
                    when (tab) {
                        Tab.Overview -> {
                            item("tiles") { Tiles(st, sd, runs, wide, !o.getBoolean("on")) }
                            if (scoreError != null) item("score_error") { Note(scoreError) }
                            overview(o, st, w, !wide, stages, failed)
                        }
                        Tab.Scores -> sd?.let { scores(o, it, w) }
                        Tab.Cards -> sd?.let { cards(o, it, w, !wide, shot, { v -> shot = v }, allCards, { v -> allCards = v }, spells) }
                        Tab.History -> history(st, w)
                    }
                }
            }
        }
    }
}

// Four across in a wide window, two per row on a phone, stacked when large text would not fit two.
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Tiles(st: JSONObject, sd: JSONObject?, runs: Int, wide: Boolean, off: Boolean) {
    val large = LocalDensity.current.fontScale > 1.3f
    val perRow = if (wide) (if (large) 2 else 4) else if (large) 1 else 2
    val best = st.getJSONArray("pairs").objects().maxOfOrNull { it.getLong("best") } ?: 0L
    val total = sd?.getJSONArray("cards")?.length() ?: 0
    val captured = sd?.getJSONArray("cards")?.objects()?.count { it.getJSONArray("story").getJSONArray(SHOTS).getInt(0) > 0 ||
        it.getJSONArray("practice").getJSONArray(SHOTS).getInt(0) > 0 } ?: 0
    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        FlowRow(Modifier.fillMaxWidth(), maxItemsInEachRow = perRow,
            horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Tile(str(R.string.home_time), playTime(st.getLong("frames")))
            Tile(str(R.string.stats_tile_runs), digits(runs.toLong()))
            Tile(str(R.string.home_best), digits(best))
            Tile(str(R.string.stats_tile_cards), if (sd != null) "$captured / $total" else "–")
        }
        if (off) Text(str(R.string.stats_off), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun androidx.compose.foundation.layout.FlowRowScope.Tile(label: String, value: String) {
    Column(Modifier.weight(1f).clip(RoundedCornerShape(16.dp)).background(MaterialTheme.colorScheme.surfaceContainer)
        .padding(horizontal = 16.dp, vertical = 12.dp)) {
        Text(label, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.titleMedium.tnum(), maxLines = 1, softWrap = false)
    }
}

// Game text (spell card names) is Japanese in every launcher language: phrase-aware breaks, not mid-word.
private fun TextStyle.cjk(t: String) = if (t.none { it in '\u3040'..'\u30ff' || it in '\u4e00'..'\u9fff' }) this else
    copy(localeList = LocaleList("ja"), lineBreak = LineBreak(LineBreak.Strategy.HighQuality, LineBreak.Strictness.Strict, LineBreak.WordBreak.Phrase))

private fun TextStyle.tnum() = copy(fontFeatureSettings = "tnum")

private class Words(private val rows: List<Setting>) {
    @Composable
    fun of(key: String, v: String): String {
        val lang = LocalLang.current
        val res = LocalStrings.current
        return rows.firstOrNull { it.e.key == key }?.e?.display(v, lang, res) ?: v
    }
}

@Composable
private fun Section(t: String) = Text(t, style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary,
    modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = 4.dp))

private class TableColumns(val headings: List<String>, val widths: List<Dp>)

@Composable
private fun tableColumns(available: Dp, first: String, second: String): TableColumns {
    val measurer = rememberTextMeasurer()
    val density = LocalDensity.current
    val style = MaterialTheme.typography.bodySmall
    val headings = listOf(first, second)
    val preferred = headings.map {
        with(density) { measurer.measure(it, style, softWrap = false).size.width.toDp() + 8.dp }.coerceAtLeast(72.dp)
    }
    val scale = (available * 0.77f / (preferred[0] + preferred[1])).coerceAtMost(1f)
    return TableColumns(headings, preferred.map { it * scale })
}

@Composable
private fun Entry(title: String, detail: String?, values: List<String>, head: Boolean = false, stacked: Boolean = false, table: TableColumns? = null) {
    val c = MaterialTheme.colorScheme
    val valueStyle = if (head) MaterialTheme.typography.bodySmall else MaterialTheme.typography.titleSmall.tnum()
    val valueColor = if (head) c.onSurfaceVariant else c.onSurface
    val columns: @Composable () -> Unit = {
        values.forEachIndexed { i, v ->
            val width = table?.widths?.get(i)
            val cell = if (width == null) Modifier else Modifier.width(width).padding(start = 8.dp)
            Text(v, cell, style = valueStyle, color = valueColor, textAlign = TextAlign.End,
                maxLines = if (table == null) 1 else Int.MAX_VALUE, softWrap = table != null)
        }
    }
    val label: @Composable () -> Unit = {
        if (head) Text(title, style = MaterialTheme.typography.bodySmall, color = valueColor)
        else EntryTitle(title)
    }
    val row = Modifier.fillMaxWidth().heightIn(min = if (head) 32.dp else 48.dp).padding(horizontal = 16.dp, vertical = 6.dp)
    if (stacked) {
        Column(row) {
            label()
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(detail.orEmpty(), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, color = c.onSurfaceVariant)
                columns()
            }
        }
    } else {
        Row(row, verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(end = 12.dp)) {
                label()
                if (detail != null) Text(detail, style = MaterialTheme.typography.bodyMedium, color = c.onSurfaceVariant)
            }
            columns()
        }
    }
}

@Composable
private fun EntryTitle(title: String) {
    val style = MaterialTheme.typography.bodyLarge.cjk(title)
    val quote = title.indexOf('「')
    if (quote <= 0) {
        Text(japaneseWrap(title, gameText = true), style = style)
        return
    }
    BoxWithConstraints {
        val measurer = rememberTextMeasurer()
        val density = LocalDensity.current
        val fits = measurer.measure(title, style, softWrap = false).size.width <= with(density) { maxWidth.roundToPx() }
        val text = if (fits) title else title.take(quote) + "\n" + title.drop(quote)
        Text(japaneseWrap(text, gameText = true), style = style)
    }
}

@Composable
private fun Note(t: String) = Text(t, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))

private fun LazyListScope.overview(o: JSONObject, st: JSONObject, w: Words, stacked: Boolean, stageCols: TableColumns, failedCols: TableColumns) {
    if (st.getInt("runs") == 0) {
        item("none") { Note(str(R.string.stats_none)) }
        return
    }
    item("pairs_h") { Section(str(R.string.stats_by_pair)) }
    items(st.getJSONArray("pairs").objects(), key = { "p" + it.getString("shot_key") + it.getString("rank_key") }) { p ->
        val n = p.getInt("runs")
        Entry("${w.of("player", p.getString("shot_key"))} · ${w.of("rank", p.getString("rank_key"))}",
            plural(R.plurals.stats_runs, n), listOf(digits(p.getLong("best"))))
    }
    val stageKeys = o.getJSONArray("stage_keys")
    item("stages_h") {
        Section(str(R.string.stats_per_stage))
        Entry(str(R.string.stats_col_stage), null, stageCols.headings, head = true, table = stageCols)
    }
    val stages = st.getJSONArray("stages").objects()
    items(stages.size, key = { "s$it" }) { i ->
        Entry(w.of("stage", stageKeys.getString(i)), null, listOf(stages[i].getInt("deaths").toString(), stages[i].getInt("bombs").toString()), table = stageCols)
    }
    val failed = st.getJSONArray("failed").objects()
    item("failed_h") {
        Section(str(R.string.stats_failed))
        if (failed.isEmpty()) Note(str(R.string.stats_empty))
        else Entry("", null, failedCols.headings, head = true, table = failedCols)
    }
    items(failed, key = { "f" + it.getInt("card") }) { c ->
        val a = c.getInt("attempts")
        val cap = c.getInt("captures")
        val no = c.getInt("card") + 1
        Entry(c.getString("name").ifEmpty { str(R.string.stats_card_no, no) }, "No. %03d".format(Locale.US, no),
            listOf((a - cap).toString(), "$cap / $a"), stacked = stacked, table = failedCols)
    }
}

private fun LazyListScope.history(st: JSONObject, w: Words) {
    item("last_h") { Section(str(R.string.stats_last)) }
    items(st.getJSONArray("last").objects()) { r ->
        val fmt = remember { SimpleDateFormat("yyyy-MM-dd HH:mm", Locale.US) }
        val mode = when (r.getString("mode")) {
            "practice" -> R.string.stats_mode_practice
            "spell" -> R.string.stats_mode_spell
            else -> R.string.stats_mode_story
        }
        val end = when (r.getString("reason")) {
            "menu" -> R.string.stats_end_menu
            "ending" -> R.string.stats_end_ending
            "retry" -> R.string.stats_end_retry
            "quit" -> R.string.stats_end_quit
            else -> R.string.stats_end_none
        }
        Entry("${w.of("player", r.getString("shot_key"))} · ${w.of("rank", r.getString("rank_key"))} · ${w.of("stage", r.getString("stage_key"))}",
            "${fmt.format(Date(r.getLong("t") * 1000))} · ${str(mode)} · ${playTime(r.getLong("frames"))}\n" +
                "${plural(R.plurals.stats_deaths, r.getInt("deaths"))} · ${plural(R.plurals.stats_bombs, r.getInt("bombs"))} · " +
                "${plural(R.plurals.stats_continues, r.getInt("continues"))} · ${str(end)}",
            listOf(digits(r.getLong("score"))))
    }
}

private fun LazyListScope.scores(o: JSONObject, sd: JSONObject, w: Words) {
    val tables = sd.getJSONArray("scores").objects()
    if (tables.isEmpty()) item("no_scores") { Note(str(R.string.stats_empty)) }
    tables.forEachIndexed { ti, t ->
        item("t$ti") { Section("${w.of("rank", t.getString("rank_key"))} · ${w.of("player", t.getString("shot_key"))}") }
        val es = t.getJSONArray("entries").objects()
        items(es.size, key = { "t$ti:$it" }) { i ->
            val e = es[i]
            val stage = if (e.getInt("stage") == 99) str(R.string.stats_cleared) else w.of("stage", e.getString("stage_key"))
            Entry("${i + 1}. ${e.getString("name").ifEmpty { "-" }}", "$stage · ${e.getString("date")}", listOf(digits(e.getLong("score"))))
        }
    }
    val shotKeys = o.getJSONArray("shot_keys")
    val rankKeys = o.getJSONArray("rank_keys")
    val clears = sd.getJSONArray("clears")
    item("clears_h") {
        Section(str(R.string.stats_clears))
        Note(str(R.string.stats_clears_hint))
    }
    val rows = (0 until clears.length()).map { s -> s to clears.getJSONArray(s) }.filter { (_, row) -> (0 until row.length()).any { row.getString(it).any(Char::isLetter) } }
    if (rows.isEmpty()) item("no_clears") { Note(str(R.string.stats_empty)) }
    items(rows, key = { "c" + it.first }) { (s, row) ->
        val marks = (0 until row.length()).filter { row.getString(it).any(Char::isLetter) }.map { "${w.of("rank", rankKeys.getString(it))} ${row.getString(it)}" }
        Entry(w.of("player", shotKeys.getString(s)), marks.joinToString(" · "), emptyList())
    }
}

private fun LazyListScope.cards(o: JSONObject, sd: JSONObject, w: Words, stacked: Boolean, shot: Int, setShot: (Int) -> Unit, all: Boolean, setAll: (Boolean) -> Unit, table: TableColumns) {
    val shotKeys = o.getJSONArray("shot_keys")
    item("cards_controls") {
        Section(str(R.string.stats_cards))
        var menu by remember { mutableStateOf(false) }
        Box(Modifier.padding(horizontal = 8.dp)) {
            TextButton(onClick = { menu = true }) {
                Text(if (shot == SHOTS) str(R.string.stats_all_shots) else w.of("player", shotKeys.getString(shot)))
                Icon(Icons.Default.ArrowDropDown, null)
            }
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                DropdownMenuItem(text = { Text(str(R.string.stats_all_shots)) }, onClick = { menu = false; setShot(SHOTS) })
                for (k in 0 until SHOTS) {
                    DropdownMenuItem(text = { Text(w.of("player", shotKeys.getString(k))) }, onClick = { menu = false; setShot(k) })
                }
            }
        }
        Row(Modifier.fillMaxWidth().toggleable(all, role = Role.Switch, onValueChange = setAll).heightIn(min = 48.dp).padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically) {
            Text(str(R.string.stats_cards_all), Modifier.weight(1f).padding(end = 12.dp), style = MaterialTheme.typography.bodyLarge)
            Switch(checked = all, onCheckedChange = null)
        }
        Entry("", null, table.headings, head = true, table = table)
    }
    val cards = sd.getJSONArray("cards").objects().filter { c ->
        all || c.getJSONArray("story").getJSONArray(SHOTS).getInt(1) != 0 || c.getJSONArray("practice").getJSONArray(SHOTS).getInt(1) != 0
    }
    if (cards.isEmpty()) item("no_cards") { Note(str(R.string.stats_empty)) }
    items(cards, key = { "card" + it.getInt("id") }) { c ->
        val s = c.getJSONArray("story").getJSONArray(shot)
        val p = c.getJSONArray("practice").getJSONArray(shot)
        val id = c.getInt("id") + 1
        Entry(c.getString("name").ifEmpty { str(R.string.stats_card_no, id) }, "No. %03d".format(Locale.US, id),
            listOf("${s.getInt(0)} / ${s.getInt(1)}", "${p.getInt(0)} / ${p.getInt(1)}"), stacked = stacked, table = table)
    }
}

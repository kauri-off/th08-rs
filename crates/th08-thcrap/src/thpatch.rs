//! thpatch repository access, patch metadata and cached downloads.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use serde_json::{Map, Value};

use crate::Progress;

pub const SERVER: &str = "https://srv.thpatch.net/";
pub const LICENCE: &str =
    "Creative Commons Attribution-ShareAlike 4.0 International (CC BY-SA 4.0)";
pub const LICENCE_URL: &str = "https://creativecommons.org/licenses/by-sa/4.0/";
const MAX_FILE: u64 = 32 << 20;
// Per fetched language, far above any real th08 patch chain.
const MAX_ITEMS: usize = 5000;
const MAX_TOTAL: u64 = 512 << 20;
// Parallel requests of one download.
const WORKERS: usize = 8;
// Room for asset requests, manifests and repository lookups.
#[cfg(any(test, target_arch = "wasm32"))]
const MAX_BROWSER_REQUESTS: usize = 4 * MAX_ITEMS;
pub(crate) const MAX_LANGUAGE_LAYERS: usize = 24;
const MAX_AUX_DEPTH: usize = 8;

// Text inputs of the importer: stringdefs + themes at the patch root; jdiff and the three spell/music
// tables under th08/. Full `th08/*.end` replacements are logic keys and are skipped.
pub fn is_text(name: &str) -> bool {
    if !safe_name(name) {
        return false;
    }
    if name == "stringdefs.js" || name == "themes.js" {
        return true;
    }
    let Some(r) = name.strip_prefix("th08/") else {
        return false;
    };
    let l = r.to_ascii_lowercase();
    l.ends_with(".jdiff") || matches!(l.as_str(), "spells.js" | "spellcomments.js" | "musiccmt.js")
}

pub(crate) fn is_th08_text(name: &str) -> bool {
    name.starts_with("th08/") && is_text(name)
}

// Texture replacements under th08/.
pub fn is_image(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    safe_name(name) && l.starts_with("th08/") && (l.ends_with(".png") || l.ends_with(".jpg"))
}

// A declared font that can serve th08: at the patch root or under th08/ (others belong to other games).
pub fn is_th08_font(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    let font = l.ends_with(".ttf") || l.ends_with(".otf") || l.ends_with(".ttc");
    font && safe_name(name) && (!name.contains('/') || l.starts_with("th08/"))
}

// Relative path of [A-Za-z0-9 _.-/] with no empty, `.` or `..` component (font names carry spaces).
fn safe_name(n: &str) -> bool {
    !n.is_empty()
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || " _.-/".contains(c))
        && n.split('/')
            .all(|c| !c.trim().is_empty() && c != "." && c != "..")
}

// `lang_xx` patch id: `lang_` + [a-z0-9-].
pub fn valid_lang(id: &str) -> bool {
    id.strip_prefix("lang_").is_some_and(|c| {
        !c.is_empty()
            && c.chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-'".contains(c))
}

// Source revision of a patch: SHA-256 (first 16 hex digits) of its `files.js` (thcrap's per-file CRC32 list), so
// a cache folder and a pack name the exact server state they came from.
pub fn revision(files_js: &[u8]) -> String {
    use sha2::Digest;
    let h = sha2::Sha256::digest(files_js);
    h.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn json_object(b: &[u8], what: &str) -> Result<Map<String, Value>> {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    match serde_json::from_slice(b).with_context(|| what.to_string())? {
        Value::Object(m) => Ok(m),
        _ => anyhow::bail!("{what}: not a JSON object"),
    }
}

// `files.js`: live file → CRC32 (deleted files are `null` and dropped).
pub fn file_list(files_js: &[u8]) -> Result<BTreeMap<String, u32>> {
    parse_file_list(files_js, false)
}

fn parse_file_list(files_js: &[u8], language: bool) -> Result<BTreeMap<String, u32>> {
    let mut files = BTreeMap::new();
    for (name, value) in json_object(files_js, "files.js")? {
        if let Some(crc) = file_crc(&value) {
            files.insert(name, crc);
        } else if language && !value.is_null() && (is_th08_text(&name) || is_image(&name)) {
            anyhow::bail!("files.js: invalid CRC for {name}");
        }
    }
    Ok(files)
}

pub(crate) fn file_crc(v: &Value) -> Option<u32> {
    u32::try_from(v.as_u64()?).ok()
}

fn split_dependency<'a>(repo: &'a str, name: &'a str) -> (&'a str, &'a str) {
    name.rsplit_once('/').unwrap_or((repo, name))
}

fn language_dependencies(meta: &Map<String, Value>) -> Result<Vec<String>> {
    let Some(deps) = meta.get("dependencies") else {
        return Ok(Vec::new());
    };
    let mut base = Vec::new();
    for dep in deps.as_array().context("dependencies must be an array")? {
        let name = dep.as_str().context("dependency must be a string")?;
        let (repo, id) = split_dependency("thpatch", name);
        if repo == "thpatch" && id.starts_with("lang_") {
            anyhow::ensure!(valid_lang(id), "invalid language dependency ID {name:?}");
            base.push(id.to_string());
        }
    }
    Ok(base)
}

// One thcrap patch: where it lives, its patch.js and file list.
pub struct Patch {
    pub repo: String,
    pub id: String,
    pub base: String,
    pub meta: Map<String, Value>,
    pub files_raw: Vec<u8>,
    pub files: BTreeMap<String, u32>,
}

impl Patch {
    pub fn key(&self) -> String {
        format!("{}/{}", self.repo, self.id)
    }

    // `dependencies`: (repo, patch); a bare name is in this patch's repo.
    pub fn dependencies(&self) -> Vec<(String, String)> {
        self.meta
            .get("dependencies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|d| split_dependency(&self.repo, d))
            .filter(|(r, p)| valid_id(r) && valid_id(p))
            .map(|(r, p)| (r.to_string(), p.to_string()))
            .collect()
    }

    // `fonts` of patch.js (file names relative to the patch).
    pub fn declared_fonts(&self) -> Vec<String> {
        self.meta
            .get("fonts")
            .and_then(Value::as_object)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default()
    }
}

#[derive(Debug)]
struct Pending(String);

impl std::fmt::Display for Pending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GET {}: not fetched yet", self.0)
    }
}

impl std::error::Error for Pending {}

// Natively a blocking HTTPS agent. In the browser requests cannot block: `get` answers from the responses the page
// fetched and records every other URL as pending; the page fetches those and runs the job again until none is left.
pub struct Client {
    #[cfg(not(target_arch = "wasm32"))]
    agent: ureq::Agent,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    replay: bool,
    #[cfg(any(test, target_arch = "wasm32"))]
    responses: Mutex<HashMap<String, Result<Vec<u8>, String>>>,
    #[cfg(any(test, target_arch = "wasm32"))]
    pending: Mutex<BTreeSet<String>>,
    // Repo id → base URL; `thpatch` is the server itself, others come from `repo.js` neighbours.
    repos: Mutex<HashMap<String, String>>,
    neighbours: Mutex<Option<Vec<String>>>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    pub fn new() -> Self {
        let repos = HashMap::from([("thpatch".to_string(), SERVER.to_string())]);
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            agent: ureq::Agent::config_builder()
                .timeout_global(Some(std::time::Duration::from_secs(60)))
                .https_only(true)
                .build()
                .into(),
            #[cfg(all(test, not(target_arch = "wasm32")))]
            replay: false,
            #[cfg(any(test, target_arch = "wasm32"))]
            responses: Mutex::default(),
            #[cfg(any(test, target_arch = "wasm32"))]
            pending: Mutex::default(),
            repos: Mutex::new(repos),
            neighbours: Mutex::new(None),
        }
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn replay() -> Self {
        Self {
            replay: true,
            ..Self::new()
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub fn get(&self, url: &str) -> Result<Vec<u8>> {
        self.get_recorded(url)
    }

    #[cfg(any(test, target_arch = "wasm32"))]
    fn get_recorded(&self, url: &str) -> Result<Vec<u8>> {
        match crate::lock(&self.responses).get(url) {
            Some(Ok(b)) => Ok(b.clone()),
            Some(Err(e)) => anyhow::bail!("GET {url}: {e}"),
            None => {
                crate::lock(&self.pending).insert(url.to_string());
                Err(Pending(url.to_string()).into())
            }
        }
    }

    // Each batch must add answers, including terminal failures, before replaying the job.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub async fn fetch_rounds<T>(
        &self,
        mut job: impl FnMut() -> Result<T>,
        mut fetch: impl AsyncFnMut(&[String]),
    ) -> Result<T> {
        loop {
            let out = job();
            let pending = std::mem::take(&mut *crate::lock(&self.pending));
            if pending.is_empty() {
                return out;
            }
            let urls: Vec<_> = pending.into_iter().collect();
            anyhow::ensure!(
                crate::lock(&self.responses).len() + urls.len() <= MAX_BROWSER_REQUESTS,
                "translation download exceeds {MAX_BROWSER_REQUESTS} browser requests"
            );
            fetch(&urls).await;
            let responses = crate::lock(&self.responses);
            anyhow::ensure!(
                urls.iter().all(|url| responses.contains_key(url)),
                "browser translation fetch did not answer every request"
            );
        }
    }

    // A response fetched by the page: the body (at most `MAX_FILE` bytes) or the error.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub fn answer(&self, url: &str, r: Result<Vec<u8>, String>) {
        let r = r.and_then(|b| {
            if b.len() as u64 > MAX_FILE {
                Err(format!("larger than {} MiB", MAX_FILE >> 20))
            } else {
                Ok(b)
            }
        });
        crate::lock(&self.responses).insert(url.to_string(), r);
    }

    // Up to three attempts: a phone's connection drops single requests of a parallel batch.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn get(&self, url: &str) -> Result<Vec<u8>> {
        #[cfg(test)]
        if self.replay {
            return self.get_recorded(url);
        }
        let read = || {
            self.agent
                .get(url)
                .call()
                .and_then(|mut r| r.body_mut().with_config().limit(MAX_FILE).read_to_vec())
        };
        for delay in [500, 1000] {
            match read() {
                Err(e @ ureq::Error::StatusCode(404)) => {
                    return Err(e).with_context(|| format!("GET {url}"));
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(delay)),
                Ok(body) => return Ok(body),
            }
        }
        read().with_context(|| format!("GET {url}"))
    }

    // Base URL of repo `id`: the server's `repo.js` neighbours are asked for their `repo.js` id until it matches.
    fn repo_base(&self, id: &str) -> Result<String> {
        if let Some(b) = crate::lock(&self.repos).get(id) {
            return Ok(b.clone());
        }
        let list = {
            let mut n = crate::lock(&self.neighbours);
            if n.is_none() {
                let repo = json_object(&self.get(&format!("{SERVER}repo.js"))?, "repo.js")?;
                *n = Some(
                    repo.get("neighbors")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .filter(|u| u.starts_with("https://"))
                        .map(|u| format!("{}/", u.trim_end_matches('/')))
                        .collect(),
                );
            }
            n.clone().unwrap_or_default()
        };
        // thpatch's own mirror first: the base patches (nmlgc) live there.
        let mut list = list;
        list.sort_by_key(|u| !u.contains(".thpatch.net/"));
        let mut pending = None;
        for u in list {
            let b = match self.get(&format!("{u}repo.js")) {
                Ok(b) => b,
                Err(e) => {
                    if e.is::<Pending>() {
                        pending.get_or_insert(e);
                    }
                    continue;
                }
            };
            let Ok(r) = json_object(&b, "repo.js") else {
                continue;
            };
            if let Some(rid) = r.get("id").and_then(Value::as_str) {
                crate::lock(&self.repos).insert(rid.to_string(), u.clone());
                if rid == id {
                    return Ok(u);
                }
            }
        }
        if let Some(e) = pending {
            return Err(e);
        }
        anyhow::bail!("repo {id}: not among the thpatch neighbours")
    }

    pub fn patch(&self, repo: &str, id: &str) -> Result<Patch> {
        let base = format!("{}{id}/", self.repo_base(repo)?);
        patch_at(|url| self.get(url), base, repo, id)
    }

    // `lang` and every patch it depends on, dependencies first (thcrap's stacking order, the language last);
    // `langs_only` follows only `lang_*` dependencies (the text layers).
    pub fn chain(&self, lang: &str, langs_only: bool, p: &dyn Progress) -> Result<Vec<Patch>> {
        chain_with(|repo, id| self.patch(repo, id), lang, langs_only, p)
    }
    // Downloads `(url, path, crc)` items in parallel, skipping files already there with the right CRC; returns the
    // failed requests.
    fn download_all(&self, items: &[(String, PathBuf, u32)], prog: &dyn Progress) -> Vec<String> {
        let crc_ok =
            |p: &Path, crc: u32| crate::vfs::read(p).is_ok_and(|b| crc32fast::hash(&b) == crc);
        let todo: Vec<&(String, PathBuf, u32)> =
            items.iter().filter(|(_, p, c)| !crc_ok(p, *c)).collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done = std::sync::atomic::AtomicUsize::new(0);
        let errors = Mutex::new(Vec::new());
        let bytes = std::sync::atomic::AtomicU64::new(0);
        prog.files(0, todo.len());
        let worker = || {
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((url, p, crc)) = todo.get(i) else {
                    break;
                };
                let r = self.get(url).and_then(|b| {
                    charge(&bytes, b.len(), url)?;
                    // The server's own list can be stale (lang_ru themes.js, 2026-11): kept, reported.
                    if crc32fast::hash(&b) != *crc {
                        prog.line(&format!(
                            "  warning: {url}: CRC32 differs from files.js (kept)"
                        ));
                    }
                    if let Some(d) = p.parent() {
                        crate::vfs::create_dir_all(d)?;
                    }
                    Ok(crate::vfs::write(p, b)?)
                });
                if let Err(e) = r {
                    crate::lock(&errors).push(format!("{e:#}"));
                }
                let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                prog.files(n, todo.len());
            }
        };
        crate::parallel(WORKERS, worker);
        errors
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub(crate) fn patch_at(
    get: impl Fn(&str) -> Result<Vec<u8>>,
    base: String,
    repo: &str,
    id: &str,
) -> Result<Patch> {
    let meta = get(&format!("{base}patch.js")).context("read patch.js");
    let files_raw = get(&format!("{base}files.js")).context("read files.js");
    let meta = json_object(&meta?, "patch.js")?;
    let files_raw = files_raw?;
    let files = parse_file_list(&files_raw, repo == "thpatch" && valid_lang(id))?;
    Ok(Patch {
        repo: repo.to_string(),
        id: id.to_string(),
        base,
        meta,
        files_raw,
        files,
    })
}

pub(crate) struct LanguagePatch<T, D = Vec<String>> {
    pub patch: T,
    pub bases: D,
    depth: usize,
}

type Frontier = BTreeMap<String, Option<String>>;

fn walk_languages<T, D: AsRef<[String]>>(
    roots: impl IntoIterator<Item = String>,
    mut load: impl FnMut(Frontier) -> Result<BTreeMap<String, (T, D)>>,
) -> Result<BTreeMap<String, LanguagePatch<T, D>>> {
    let mut pending: Frontier = roots.into_iter().map(|id| (id, None)).collect();
    let mut seen: BTreeSet<_> = pending.keys().cloned().collect();
    let mut graph = BTreeMap::new();
    for depth in 0..MAX_LANGUAGE_LAYERS {
        if pending.is_empty() {
            break;
        }
        for (id, (patch, bases)) in load(std::mem::take(&mut pending))? {
            for base in bases.as_ref() {
                if seen.insert(base.clone()) {
                    pending.insert(base.clone(), Some(id.clone()));
                }
            }
            graph.insert(
                id,
                LanguagePatch {
                    patch,
                    bases,
                    depth,
                },
            );
        }
    }
    if let Some((id, _)) = pending.first_key_value() {
        anyhow::bail!("language {id}: patch dependency chain exceeds {MAX_LANGUAGE_LAYERS} layers");
    }
    Ok(graph)
}

pub(crate) fn load_languages<T: Send>(
    roots: impl IntoIterator<Item = String>,
    load: impl Fn(&str) -> Result<Patch> + Sync,
    project: impl Fn(Patch) -> T + Sync,
) -> Result<BTreeMap<String, LanguagePatch<T>>> {
    walk_languages(roots, |pending| {
        let batch: Vec<_> = pending.into_iter().collect();
        let rows = Mutex::new(BTreeMap::new());
        let next = std::sync::atomic::AtomicUsize::new(0);
        crate::parallel(WORKERS.min(batch.len()), || {
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((id, parent)) = batch.get(i) else {
                    break;
                };
                let row = load(id)
                    .and_then(|patch| {
                        let bases =
                            language_dependencies(&patch.meta).context("patch.js dependencies")?;
                        Ok((project(patch), bases))
                    })
                    .with_context(|| match parent {
                        Some(parent) => format!("language {id} required by {parent}"),
                        None => format!("language {id}"),
                    });
                crate::lock(&rows).insert(id.clone(), row);
            }
        });
        rows.into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .into_iter()
            .map(|(id, row)| Ok((id, row?)))
            .collect()
    })
}

pub(crate) fn check_language_chain<T>(
    id: &str,
    patches: &BTreeMap<String, LanguagePatch<T>>,
) -> Result<()> {
    walk_languages([id.to_string()], |pending| {
        Ok(pending
            .into_keys()
            .map(|id| {
                let bases = patches[&id].bases.as_slice();
                (id, ((), bases))
            })
            .collect())
    })?;
    Ok(())
}

enum Visit {
    Enter {
        repo: String,
        id: String,
        depth: usize,
        required: bool,
    },
    Emit(Patch),
}

pub(crate) fn chain_with(
    load: impl Fn(&str, &str) -> Result<Patch> + Sync,
    lang: &str,
    langs_only: bool,
    p: &dyn Progress,
) -> Result<Vec<Patch>> {
    anyhow::ensure!(valid_lang(lang), "{lang}: not a lang_xx patch id");
    let mut languages = load_languages(
        [lang.to_string()],
        |id| load("thpatch", id),
        std::convert::identity,
    )?;
    let mut todo = vec![Visit::Enter {
        repo: "thpatch".into(),
        id: lang.into(),
        depth: 0,
        required: true,
    }];
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut pending = None;
    while let Some(visit) = todo.pop() {
        let (repo, id, depth, required) = match visit {
            Visit::Enter {
                repo,
                id,
                depth,
                required,
            } => (repo, id, depth, required),
            Visit::Emit(patch) => {
                out.push(patch);
                continue;
            }
        };
        let key = format!("{repo}/{id}");
        if (langs_only && !valid_lang(&id)) || seen.contains(&key) {
            continue;
        }
        let language = repo == "thpatch" && valid_lang(&id);
        if depth > MAX_AUX_DEPTH && !required {
            anyhow::ensure!(
                !language || languages.contains_key(&id),
                "language {id}: patch dependency chain exceeds eight levels"
            );
            continue;
        }
        seen.insert(key);
        let node = if language {
            languages.remove(&id)
        } else {
            None
        };
        let in_graph = node.is_some();
        let (patch, aux_depth) = if let Some(node) = node {
            // A long-first language path can still have a short route for auxiliary dependencies.
            let aux_depth = if depth > MAX_AUX_DEPTH {
                node.depth
            } else {
                depth
            };
            (node.patch, aux_depth)
        } else {
            match load(&repo, &id) {
                Ok(patch) => (patch, depth),
                Err(e) if e.is::<Pending>() => {
                    pending.get_or_insert_with(|| e.context(format!("dependency {repo}/{id}")));
                    continue;
                }
                Err(e) if !language => {
                    p.line(&format!("  dependency {repo}/{id}: {e:#}"));
                    continue;
                }
                Err(e) => return Err(e).with_context(|| format!("language {id}")),
            }
        };
        let deps = patch.dependencies();
        todo.push(Visit::Emit(patch));
        todo.extend(deps.into_iter().rev().map(|(repo, id)| {
            let required = in_graph && repo == "thpatch" && valid_lang(&id);
            let depth = if required { depth } else { aux_depth } + 1;
            Visit::Enter {
                repo,
                id,
                depth,
                required,
            }
        }));
    }
    match pending {
        Some(e) => Err(e),
        None => Ok(out),
    }
}

fn check_count(lang: &str, n: usize) -> Result<()> {
    anyhow::ensure!(
        n <= MAX_ITEMS,
        "{lang}: {n} files listed, more than {MAX_ITEMS}"
    );
    Ok(())
}

// Adds a body to the running byte total of one fetch; past `MAX_TOTAL` the download fails.
fn charge(total: &std::sync::atomic::AtomicU64, len: usize, url: &str) -> Result<()> {
    let len = len as u64;
    let before = total.fetch_add(len, std::sync::atomic::Ordering::Relaxed);
    anyhow::ensure!(
        before + len <= MAX_TOTAL,
        "{url}: language larger than {} MiB",
        MAX_TOTAL >> 20
    );
    Ok(())
}

// A font declared by a patch of the chain: patch key, declared name, local file (None = not available), status.
#[derive(Clone, Debug)]
pub struct FontDecl {
    pub patch: String,
    pub name: String,
    pub file: Option<PathBuf>,
    pub status: String,
}

// The fonts of a chain (language first, then its dependencies from the last applied) and the th08 game face: the
// `font` of the first th08.js in that order (thcrap: a later patch overrides an earlier one).
pub struct Fonts {
    pub face: Option<(String, String)>,
    pub decls: Vec<FontDecl>,
}

// A fetched language: cache folder (`files.js`, `patch.js`, `SOURCE.txt`, `th08/…`, `fonts/<repo>_<patch>/…`,
// `base/<lang>/…` = the text of the languages it builds on), its text layers (base languages first, `dir` last) and
// its fonts.
pub struct Fetched {
    pub dir: PathBuf,
    pub layers: Vec<PathBuf>,
    pub title: String,
    pub fonts: Fonts,
}

// Downloads the th08 text (and with `full` the images and fonts) of `lang` into `<cache>/<lang>/<revision>/`.
pub fn fetch(
    c: &Client,
    lang: &str,
    cache: &Path,
    full: bool,
    p: &dyn Progress,
) -> Result<Fetched> {
    let chain = c.chain(lang, !full, p)?;
    let me = chain.last().context("empty chain")?;
    // Language patches of the chain (a variant such as lang_en-gb on lang_en), base first.
    let langs: Vec<&Patch> = chain
        .iter()
        .filter(|q| q.repo == "thpatch" && valid_lang(&q.id))
        .collect();
    let rev = if langs.len() > 1 {
        revision(
            &langs
                .iter()
                .flat_map(|q| q.files_raw.clone())
                .collect::<Vec<u8>>(),
        )
    } else {
        revision(&me.files_raw)
    };
    let dir = cache.join(lang).join(&rev);
    crate::vfs::create_dir_all(&dir)?;
    let mut layers = Vec::new();
    let mut items: Vec<(String, PathBuf, u32)> = Vec::new();
    for q in &langs {
        let d = if q.id == me.id {
            dir.clone()
        } else {
            dir.join("base").join(&q.id)
        };
        items.extend(
            q.files
                .iter()
                .filter(|(n, _)| {
                    is_text(n)
                        || (full && is_image(n))
                        || (q.id == me.id && n.as_str() == "th08.js")
                })
                .map(|(n, c)| (format!("{}{n}", q.base), d.join(n), *c)),
        );
        layers.push(d);
    }
    let mut decls = Vec::new();
    let mut face = None;
    if full {
        for q in chain.iter().rev() {
            let sub = format!("{}_{}", q.repo, q.id);
            if face.is_none()
                && let Some(&crc) = q.files.get("th08.js")
            {
                let path = dir.join("fonts").join(&sub).join("th08.js");
                let e = c.download_all(&[(format!("{}th08.js", q.base), path.clone(), crc)], p);
                if e.is_empty()
                    && let Ok(m) = crate::vfs::read(&path)
                        .map_err(anyhow::Error::from)
                        .and_then(|b| json_object(&b, "th08.js"))
                    && let Some(f) = m.get("font").and_then(Value::as_str)
                {
                    face = Some((q.key(), f.to_string()));
                }
            }
            for name in q.declared_fonts() {
                let (file, status) = if !is_th08_font(&name) {
                    (None, "for another game, skipped".to_string())
                } else if let Some(&crc) = q.files.get(&name) {
                    let path = dir.join("fonts").join(&sub).join(&name);
                    items.push((
                        format!("{}{}", q.base, name.replace(' ', "%20")),
                        path.clone(),
                        crc,
                    ));
                    (Some(path), "downloaded".to_string())
                } else {
                    (None, "declared, not on the server".to_string())
                };
                decls.push(FontDecl {
                    patch: q.key(),
                    name,
                    file,
                    status,
                });
            }
        }
    }
    let todo = items.len();
    check_count(lang, todo)?;
    p.line(&format!(
        "{lang} revision {rev}: {todo} files ({}, {LICENCE}) in {}",
        me.base,
        dir.display()
    ));
    let errors = c.download_all(&items, p);
    anyhow::ensure!(errors.is_empty(), "{lang}: {}", errors.join("; "));
    crate::vfs::write(dir.join("files.js"), &me.files_raw)?;
    crate::vfs::write(dir.join("patch.js"), serde_json::to_vec_pretty(&me.meta)?)?;
    if !crate::vfs::is_file(&dir.join("SOURCE.txt")) {
        let now = jiff::Timestamp::now();
        crate::vfs::write(
            dir.join("SOURCE.txt"),
            format!(
                "url {}\nretrieved {}\nrevision {rev}\n",
                me.base,
                now.strftime("%Y-%m-%d %H:%M UTC")
            ),
        )?;
    }
    let title = me
        .meta
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Ok(Fetched {
        dir,
        layers,
        title,
        fonts: Fonts { face, decls },
    })
}

// Text layers of a local thcrap `lang_xx` folder: the `lang_*` patches it depends on (`<repos>/<repo>/<patch>/`,
// base first), then the folder itself.
pub fn local_layers(lang_dir: &Path) -> Vec<PathBuf> {
    let repos = lang_dir.parent().and_then(Path::parent);
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    local_visit(repos, lang_dir, &mut out, &mut seen, 0);
    out
}

fn local_visit(
    repos: Option<&Path>,
    d: &Path,
    out: &mut Vec<PathBuf>,
    seen: &mut std::collections::HashSet<PathBuf>,
    depth: usize,
) {
    if depth > 8 || !seen.insert(d.to_path_buf()) {
        return;
    }
    let repo = d
        .parent()
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().into_owned());
    let meta = crate::vfs::read(d.join("patch.js"))
        .ok()
        .and_then(|b| json_object(&b, "patch.js").ok());
    for dep in meta
        .iter()
        .filter_map(|m| m.get("dependencies").and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
    {
        let (r, p) = split_dependency(repo.as_deref().unwrap_or_default(), dep);
        if let Some(root) = repos
            && valid_id(r)
            && valid_lang(p)
        {
            local_visit(repos, &root.join(r).join(p), out, seen, depth + 1);
        }
    }
    if depth == 0 || crate::vfs::is_dir(d) {
        out.push(d.to_path_buf());
    }
}

// The same for a local thcrap install: `<repos>/<repo>/<patch>/` folders (the language folder is one of them).
pub fn local_fonts(lang_dir: &Path) -> Fonts {
    let repos = lang_dir.parent().and_then(Path::parent);
    let repo_of = |d: &Path| {
        d.parent()
            .and_then(Path::file_name)
            .map_or_else(|| "local".to_string(), |s| s.to_string_lossy().into_owned())
    };
    let read = |d: &Path, f: &str| {
        crate::vfs::read(d.join(f))
            .ok()
            .and_then(|b| json_object(&b, f).ok())
    };
    // Depth-first like `Client::chain`, then the language first.
    let mut order: Vec<(String, PathBuf, Map<String, Value>)> = Vec::new();
    let mut stack = vec![(repo_of(lang_dir), lang_dir.to_path_buf(), 0usize)];
    let mut seen = std::collections::HashSet::new();
    while let Some((repo, d, depth)) = stack.pop() {
        let id = d
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if depth > 8 || !seen.insert(format!("{repo}/{id}")) {
            continue;
        }
        let Some(meta) = read(&d, "patch.js") else {
            continue;
        };
        for dep in meta
            .get("dependencies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let (r, p) = split_dependency(&repo, dep);
            if let Some(root) = repos
                && valid_id(r)
                && valid_id(p)
            {
                stack.push((r.to_string(), root.join(r).join(p), depth + 1));
            }
        }
        order.push((format!("{repo}/{id}"), d, meta));
    }
    let mut face = None;
    let mut decls = Vec::new();
    for (key, d, meta) in &order {
        if face.is_none()
            && let Some(f) = read(d, "th08.js")
                .and_then(|m| m.get("font").and_then(Value::as_str).map(str::to_string))
        {
            face = Some((key.clone(), f));
        }
        for name in meta
            .get("fonts")
            .and_then(Value::as_object)
            .map(|m| m.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            let p = d.join(&name);
            let (file, status) = if !is_th08_font(&name) {
                (None, "for another game, skipped".to_string())
            } else if crate::vfs::is_file(&p) {
                (Some(p), "local file".to_string())
            } else {
                (None, "declared, not installed".to_string())
            };
            decls.push(FontDecl {
                patch: key.clone(),
                name,
                file,
                status,
            });
        }
    }
    Fonts { face, decls }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn ready<T>(future: impl Future<Output = T>) -> T {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(future).poll(&mut context) {
        std::task::Poll::Ready(result) => result,
        std::task::Poll::Pending => panic!("test fetch suspended"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    const TEXT: &[u8] = br#"{"1":"Translated"}"#;
    #[cfg(not(target_arch = "wasm32"))]
    const SIBLINGS: usize = 14;

    #[cfg(not(target_arch = "wasm32"))]
    fn install_fixture(url: &str, deep: bool) -> Vec<u8> {
        const MIRROR: &str = "https://mirror.invalid/";
        if url == format!("{SERVER}repo.js") {
            assert!(deep);
            return serde_json::to_vec(&serde_json::json!({"neighbors": [MIRROR]})).unwrap();
        }
        if url == format!("{MIRROR}repo.js") {
            return br#"{"id":"mirror"}"#.to_vec();
        }
        let path = url
            .strip_prefix(SERVER)
            .or_else(|| url.strip_prefix(MIRROR))
            .unwrap();
        let (id, name) = path.split_once('/').unwrap();
        let (prefix, n) = id.rsplit_once('-').unwrap();
        let n: usize = n.parse().unwrap();
        let root = id == "lang_step-0";
        let has_text =
            (prefix == "lang_step" && n + 1 == MAX_LANGUAGE_LAYERS) || prefix == "lang_extra";
        let body = match name {
            "patch.js" => {
                let mut deps = Vec::new();
                match prefix {
                    "lang_step" => {
                        if n + 1 < MAX_LANGUAGE_LAYERS {
                            deps.push(format!("lang_step-{}", n + 1));
                        }
                        if root && deep {
                            deps.extend((0..SIBLINGS).map(|i| format!("mirror/aux{i}-1")));
                        } else if root {
                            deps.extend((0..SIBLINGS).map(|i| format!("aux-{i}")));
                        }
                    }
                    "aux" => deps.push(format!("thpatch/lang_extra-{n}")),
                    "lang_extra" if deep => deps.push("thpatch/too_deep".into()),
                    "lang_extra" => (),
                    aux => {
                        let i = aux.strip_prefix("aux").unwrap();
                        assert!(url.starts_with(MIRROR));
                        if n + 1 < MAX_AUX_DEPTH {
                            deps.push(format!("{aux}-{}", n + 1));
                        } else {
                            deps.push(format!("thpatch/lang_extra-{i}"));
                        }
                    }
                }
                let mut meta = serde_json::json!({"dependencies": deps});
                if deep && root {
                    meta["fonts"] = serde_json::json!({"fixture.ttf": true});
                }
                meta
            }
            "files.js" if has_text => serde_json::json!({"th08/spells.js": crc32fast::hash(TEXT)}),
            "files.js" if deep && root => serde_json::json!({
                "th08.js": crc32fast::hash(br#"{"font":"Fixture"}"#),
                "fixture.ttf": crc32fast::hash(b"font bytes")
            }),
            "files.js" => serde_json::json!({}),
            "th08/spells.js" if has_text => return TEXT.to_vec(),
            "th08.js" if deep && root => return br#"{"font":"Fixture"}"#.to_vec(),
            "fixture.ttf" if deep && root => return b"font bytes".to_vec(),
            _ => panic!("unexpected request for {path}"),
        };
        serde_json::to_vec(&body).unwrap()
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn browser_install_fetches_text_after_wide_auxiliary_dependencies() {
        for deep in [false, true] {
            let c = Client::replay();
            let dir = std::env::temp_dir().join(format!(
                "th08-browser-install-{}-{deep}",
                std::process::id()
            ));
            let mut rounds = 0;
            let f = ready(c.fetch_rounds(
                || crate::manage::fetch(&c, "lang_step-0", &dir, &crate::Stdout),
                async |pending| {
                    rounds += 1;
                    for url in pending {
                        c.answer(url, Ok(install_fixture(url, deep)));
                    }
                },
            ))
            .unwrap();
            let bases: Vec<_> = f.layers[..f.layers.len() - 1]
                .iter()
                .map(|p| p.file_name().unwrap().to_str().unwrap())
                .collect();
            let expected: Vec<_> = (1..MAX_LANGUAGE_LAYERS)
                .rev()
                .map(|n| format!("lang_step-{n}"))
                .chain((0..SIBLINGS).map(|n| format!("lang_extra-{n}")))
                .collect();
            assert_eq!(bases, expected);
            assert_eq!(f.layers.last(), Some(&f.dir));
            for layer in &f.layers[MAX_LANGUAGE_LAYERS - 1..f.layers.len() - 1] {
                assert_eq!(
                    crate::vfs::read(layer.join("th08/spells.js")).unwrap(),
                    TEXT
                );
            }
            if deep {
                assert_eq!(
                    f.fonts.face,
                    Some(("thpatch/lang_step-0".into(), "Fixture".into()))
                );
                let font = f.fonts.decls[0].file.as_ref().unwrap();
                assert_eq!(crate::vfs::read(font).unwrap(), b"font bytes");
            }
            std::fs::remove_dir_all(dir).unwrap();
            let auxiliary_rounds = if deep { 2 + MAX_AUX_DEPTH } else { 2 };
            assert_eq!(rounds, MAX_LANGUAGE_LAYERS + auxiliary_rounds + 1);
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn browser_chain_only_skips_terminal_auxiliary_errors() {
        #[derive(Default)]
        struct Lines(Mutex<Vec<String>>);

        impl Progress for Lines {
            fn line(&self, line: &str) {
                crate::lock(&self.0).push(line.to_string());
            }
        }

        for (id, response, reason, optional) in [
            ("aux-0", Err("HTTP 404".into()), "HTTP 404", true),
            ("aux-0", Ok(b"[".to_vec()), "patch.js", true),
            ("lang_extra-0", Err("HTTP 404".into()), "HTTP 404", false),
            ("lang_extra-0", Ok(b"[".to_vec()), "patch.js", false),
            ("lang_step-1", Err("HTTP 404".into()), "HTTP 404", false),
            ("lang_step-1", Ok(b"[".to_vec()), "patch.js", false),
        ] {
            let c = Client::replay();
            let p = Lines::default();
            let target = format!("{SERVER}{id}/patch.js");
            let mut failed_requests = 0;
            let result = ready(c.fetch_rounds(
                || c.chain("lang_step-0", false, &p),
                async |pending| {
                    for url in pending {
                        if *url == target {
                            failed_requests += 1;
                            c.answer(url, response.clone());
                        } else {
                            c.answer(url, Ok(install_fixture(url, false)));
                        }
                    }
                },
            ));
            assert_eq!(failed_requests, 1);
            if optional {
                let chain = result.unwrap();
                assert!(
                    !chain
                        .iter()
                        .any(|patch| patch.id == id || patch.id == "lang_extra-0")
                );
                assert!(chain.iter().any(|patch| patch.id == "lang_extra-1"));
                assert!(
                    crate::lock(&p.0)
                        .iter()
                        .any(|line| line.contains(id) && line.contains(reason))
                );
            } else {
                let error = format!("{:#}", result.err().unwrap());
                assert!(error.contains(id) && error.contains(reason), "{error}");
            }
            assert!(
                crate::lock(&p.0)
                    .iter()
                    .all(|line| !line.contains("not fetched yet"))
            );
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn browser_fetch_requires_answers_and_allows_final_replay_at_request_limit() {
        let c = Client::replay();
        let unanswered = ready(c.fetch_rounds(|| c.get("missing"), async |_| {})).unwrap_err();
        assert!(unanswered.to_string().contains("did not answer"));

        let mut batches = 0;
        let result = ready(c.fetch_rounds(
            || {
                for n in 0..MAX_BROWSER_REQUESTS - 1 {
                    let _ = c.get(&n.to_string());
                }
                c.get("last")
            },
            async |urls| {
                batches += 1;
                for url in urls {
                    let response = if url == "last" {
                        Err("HTTP 404".into())
                    } else {
                        Ok(Vec::new())
                    };
                    c.answer(url, response);
                }
            },
        ));
        assert_eq!(batches, 1);
        assert_eq!(result.unwrap_err().to_string(), "GET last: HTTP 404");
        let exceeded = ready(c.fetch_rounds(
            || c.get("one-more"),
            async |_| {
                panic!("request limit must stop further fetches");
            },
        ))
        .unwrap_err();
        assert!(exceeded.to_string().contains("exceeds"));
    }

    #[test]
    fn download_caps() {
        #[cfg(not(target_arch = "wasm32"))]
        assert!(Client::new().agent.config().https_only());
        assert!(check_count("lang_en", MAX_ITEMS).is_ok());
        assert!(check_count("lang_en", MAX_ITEMS + 1).is_err());
        let t = std::sync::atomic::AtomicU64::new(0);
        assert!(charge(&t, (MAX_TOTAL - 1) as usize, "a").is_ok());
        assert!(charge(&t, 1, "b").is_ok());
        assert!(charge(&t, 1, "c").is_err());
    }

    #[test]
    fn file_filter() {
        assert!(is_text("stringdefs.js"));
        assert!(is_text("th08/msg1a.dat.jdiff"));
        assert!(is_image("th08/data/text/stg1txt.png"));
        assert!(!is_text("th08/data/text/stg1txt.png"));
        assert!(is_text("th08/spells.js"));
        assert!(!is_text("th08/end00a.end"));
        assert!(!is_text("th08.js"));
        assert!(!is_text("th07/msg1.dat.jdiff"));
        assert!(!is_image("th08/../x.png"));
        assert!(!is_image("/th08/x.png"));
        assert!(!is_image("th08/a\\b.png"));
        assert!(is_th08_font("PT Sans-Narrow.ttf") && is_th08_font("th08/MyriadPro-Cond.otf"));
        assert!(!is_th08_font("th175/data/font/ipam.ttf") && !is_th08_font("x.png"));
        assert!(valid_lang("lang_pt-br") && !valid_lang("lang_") && !valid_lang("lang_../x"));
    }

    // A local thcrap install: `<repos>/thpatch/lang_en-gb` on `lang_en`; non-language dependencies are not text layers.
    #[test]
    fn local_text_layers() {
        let root = std::env::temp_dir().join(format!("th08-local-{}", std::process::id()));
        let repo = root.join("thpatch");
        for (id, deps) in [
            ("lang_en-gb", r#"["lang_en"]"#),
            ("lang_en", r#"["nmlgc/base_tsa"]"#),
        ] {
            std::fs::create_dir_all(repo.join(id)).unwrap();
            std::fs::write(
                repo.join(id).join("patch.js"),
                format!(r#"{{"dependencies": {deps}}}"#),
            )
            .unwrap();
        }
        let l = local_layers(&repo.join("lang_en-gb"));
        assert_eq!(l, [repo.join("lang_en"), repo.join("lang_en-gb")]);
        assert_eq!(local_layers(&repo.join("lang_en")), [repo.join("lang_en")]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn files_list_drops_deleted() {
        let l = file_list(br#"{"b.js": 5, "a.js": null, "c": "x"}"#).unwrap();
        assert_eq!(l.into_iter().collect::<Vec<_>>(), [("b.js".to_string(), 5)]);
    }

    #[test]
    fn dependencies_and_fonts() {
        let meta = json_object(
            br#"{"dependencies": ["nmlgc/script_latin", "PookChang'e/extra", "base", "../x"], "fonts": {"A.ttf": true}}"#,
            "t",
        )
        .unwrap();
        let p = Patch {
            repo: "thpatch".into(),
            id: "lang_xx".into(),
            base: String::new(),
            meta,
            files_raw: Vec::new(),
            files: BTreeMap::new(),
        };
        let d = p.dependencies();
        assert_eq!(
            d,
            [
                ("nmlgc".into(), "script_latin".into()),
                ("PookChang'e".into(), "extra".into()),
                ("thpatch".into(), "base".into())
            ]
        );
        assert_eq!(p.declared_fonts(), ["A.ttf"]);
    }

    #[test]
    fn catalog_language_dependencies() {
        let deps = br#"{"dependencies":["PookChang'e/fonts","team/repo/lang_other","base.pack","lang_base","thpatch/lang_second"]}"#;
        assert_eq!(
            language_dependencies(&json_object(deps, "patch.js").unwrap()).unwrap(),
            ["lang_base", "lang_second"]
        );
        assert_eq!(
            split_dependency("thpatch", "team/repo/lang_other"),
            ("team/repo", "lang_other")
        );
        let meta = json_object(br#"{"dependencies":["thpatch/lang_%2f"]}"#, "patch.js").unwrap();
        let error = language_dependencies(&meta).unwrap_err();
        assert!(error.to_string().contains("thpatch/lang_%2f"));
    }
}

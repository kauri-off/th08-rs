//! Translation pack discovery, coverage, installation and removal.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::Progress;
use crate::build::{self, Options, Summary};
use crate::thcrap::Vanilla;
use crate::thpatch::{self, Client};

// Text files of a complete th08 translation: 32 msg, 12 ending jdiffs, spells / spell comments / music comments.
const TEXT_FILES: usize = 32 + 12 + 3;

// A server language with th08 files.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerLang {
    // `lang_xx`.
    pub id: String,
    pub title: String,
    // Language patches it builds on (`lang_en` for `lang_en-gb`), nearest first.
    pub base: Vec<String>,
    // th08 text files of the language itself, out of `TEXT_FILES`.
    pub text_files: usize,
    // The same with its base languages (what a pack of it covers; base text shows where it lacks its own).
    pub chain_files: usize,
    pub images: usize,
    // `thpatch::revision` of its `files.js` (an installed pack of the same revision is up to date when it has no
    // base languages).
    pub revision: String,
}

impl ServerLang {
    pub fn code(&self) -> &str {
        self.id.strip_prefix("lang_").unwrap_or(&self.id)
    }

    // Share of the th08 text files the language translates itself, 0–100: an estimate before download (the exact
    // slot coverage comes with the import).
    pub fn estimate(&self) -> f64 {
        100.0 * self.text_files as f64 / TEXT_FILES as f64
    }
}

// Every server language that has (or inherits) th08 files, by id.
pub fn server_languages(c: &Client) -> Result<Vec<ServerLang>> {
    server_languages_with(|url| c.get(url))
}

struct CatalogPatch {
    text: BTreeSet<String>,
    images: usize,
    revision: String,
}

impl From<thpatch::Patch> for CatalogPatch {
    fn from(patch: thpatch::Patch) -> Self {
        let mut text = BTreeSet::new();
        let mut images = 0;
        for name in patch.files.into_keys() {
            if thpatch::is_th08_text(&name) {
                text.insert(name);
            } else if thpatch::is_image(&name) {
                images += 1;
            }
        }
        Self {
            text,
            images,
            revision: thpatch::revision(&patch.files_raw),
        }
    }
}

fn server_languages_with(get: impl Fn(&str) -> Result<Vec<u8>> + Sync) -> Result<Vec<ServerLang>> {
    let raw = get(&format!("{}repo.js", thpatch::SERVER)).context("read repo.js")?;
    let repo = thpatch::json_object(&raw, "repo.js")?;
    let langs: BTreeMap<_, _> = repo
        .get("patches")
        .and_then(serde_json::Value::as_object)
        .context("repo.js: no patches")?
        .iter()
        .filter(|(id, _)| thpatch::valid_lang(id))
        .map(|(id, title)| (id.as_str(), title.as_str().unwrap_or("")))
        .collect();
    let patches = thpatch::load_languages(
        langs.keys().map(|&id| id.to_string()),
        |id| thpatch::patch_at(&get, format!("{}{id}/", thpatch::SERVER), "thpatch", id),
        CatalogPatch::from,
    )?;
    let mut out = Vec::new();
    for (id, title) in langs {
        thpatch::check_language_chain(id, &patches).with_context(|| format!("language {id}"))?;
        let root = &patches[id];
        let mut base = Vec::new();
        let mut text: BTreeSet<_> = root.patch.text.iter().collect();
        let mut images = root.patch.images;
        let mut seen = BTreeSet::from([id]);
        let mut todo: Vec<_> = root.bases.iter().rev().map(String::as_str).collect();
        while let Some(lang) = todo.pop() {
            if seen.insert(lang) {
                let node = &patches[lang];
                text.extend(&node.patch.text);
                images = images.max(node.patch.images);
                todo.extend(node.bases.iter().rev().map(String::as_str));
                base.push(lang.to_string());
            }
        }
        let chain_files = text.len().min(TEXT_FILES);
        if chain_files + images == 0 {
            continue;
        }
        out.push(ServerLang {
            id: id.to_string(),
            title: title.to_string(),
            base,
            text_files: root.patch.text.len().min(TEXT_FILES),
            chain_files,
            images,
            revision: root.patch.revision.clone(),
        });
    }
    Ok(out)
}

// Key kind → (translated, total) slots.
pub type PerKind = BTreeMap<String, (usize, usize)>;

// Exact slot coverage of a language from a text-only download (cached): overall % and per key kind (have, total).
pub fn coverage(
    c: &Client,
    id: &str,
    cache: &Path,
    v: &Vanilla,
    p: &dyn Progress,
) -> Result<(f64, PerKind)> {
    let f = thpatch::fetch(c, id, cache, false, p)?;
    let lang = crate::thcrap::Lang::read_layers(&f.layers)?;
    let mut report = crate::thcrap::Report::default();
    let tables = crate::thcrap::import(&lang, v, &mut report);
    let per = crate::thcrap::coverage(|k| tables.values().any(|t| t.contains_key(k)), v);
    let (have, n) = per.values().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let pct = if n == 0 {
        0.0
    } else {
        100.0 * have as f64 / n as f64
    };
    Ok((pct, per))
}

pub fn packs_dir(config: &Path) -> PathBuf {
    config.join("packs")
}

pub fn cache_dir(config: &Path) -> PathBuf {
    config.join("thcrap")
}

fn lang_id(code: &str) -> Result<String> {
    let id = if code.starts_with("lang_") {
        code.to_string()
    } else {
        format!("lang_{code}")
    };
    anyhow::ensure!(thpatch::valid_lang(&id), "{code}: not a language code");
    Ok(id)
}

// Downloads (or updates) `code` and builds its pack into `<config>/packs/lang_<code>`; the previous pack is replaced
// only once the new one is complete.
pub fn install(
    c: &Client,
    code: &str,
    v: &Vanilla,
    config: &Path,
    p: &dyn Progress,
) -> Result<Summary> {
    let id = lang_id(code)?;
    let f = thpatch::fetch(c, &id, &cache_dir(config), true, p)?;
    install_fetched(&id, &f, v, config, p)
}

// Downloads the files `install` needs into the cache (the browser's first step: it fetches, then builds).
pub fn fetch(c: &Client, code: &str, config: &Path, p: &dyn Progress) -> Result<thpatch::Fetched> {
    thpatch::fetch(c, &lang_id(code)?, &cache_dir(config), true, p)
}

// The build step of `install` over a finished download.
pub fn install_fetched(
    code: &str,
    f: &thpatch::Fetched,
    v: &Vanilla,
    config: &Path,
    p: &dyn Progress,
) -> Result<Summary> {
    let id = lang_id(code)?;
    let cache = cache_dir(config);
    let packs = packs_dir(config);
    crate::vfs::create_dir_all(&packs)?;
    let tmp = packs.join(format!(".{id}.new"));
    if crate::vfs::exists(&tmp) {
        crate::vfs::remove_dir_all(&tmp)?;
    }
    let mut sum = build::build_pack(
        &id,
        &f.title,
        &f.layers,
        &f.fonts,
        v,
        &tmp,
        Options::default(),
        p,
    )?;
    let dst = packs.join(&id);
    if crate::vfs::exists(&dst) {
        crate::vfs::remove_dir_all(&dst).with_context(|| format!("remove {}", dst.display()))?;
    }
    crate::vfs::rename(&tmp, &dst)?;
    sum.out = dst;
    // Older revisions of this language in the cache are not needed any more.
    for e in crate::vfs::list(&cache.join(&id)).into_iter().flatten() {
        if e != f.dir {
            let _ = crate::vfs::remove_dir_all(e);
        }
    }
    Ok(sum)
}

// Removes the pack `lang_<code>` from `<config>/packs` and its download cache.
pub fn remove(code: &str, config: &Path) -> Result<()> {
    let id = lang_id(code)?;
    let dst = packs_dir(config).join(&id);
    anyhow::ensure!(
        crate::vfs::is_file(&dst.join("pack.toml")),
        "{}: no installed pack",
        dst.display()
    );
    crate::vfs::remove_dir_all(&dst)?;
    let _ = crate::vfs::remove_dir_all(cache_dir(config).join(&id));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_install_follow_long_first_shared_base() {
        let get = |url: &str| {
            let path = url.strip_prefix(thpatch::SERVER).unwrap();
            let Some((id, manifest)) = path.split_once('/') else {
                return Ok(br#"{"patches":{"lang_top":"Top"}}"#.to_vec());
            };
            if manifest == "files.js" {
                return Ok(if id == "lang_shared" {
                    br#"{"th08/spells.js":7}"#.to_vec()
                } else {
                    b"{}".to_vec()
                });
            }
            let deps = match id {
                "lang_top" => vec!["lang_step-1".into(), "thpatch/lang_shared".into()],
                "lang_shared" => vec!["lang_top".into(), "aux".into()],
                "aux" => Vec::new(),
                step => match step
                    .strip_prefix("lang_step-")
                    .unwrap()
                    .parse::<usize>()
                    .unwrap()
                {
                    8 => vec!["lang_shared".into()],
                    n => vec![format!("lang_step-{}", n + 1)],
                },
            };
            Ok(serde_json::to_vec(&serde_json::json!({"dependencies": deps})).unwrap())
        };
        let catalog = server_languages_with(get).unwrap();
        let steps: Vec<_> = (1..=8).map(|n| format!("lang_step-{n}")).collect();
        let mut bases = steps.clone();
        bases.push("lang_shared".into());
        assert_eq!(catalog[0].base, bases);
        assert_eq!((catalog[0].text_files, catalog[0].chain_files), (0, 1));

        bases.reverse();
        bases.push("lang_top".into());
        for langs_only in [true, false] {
            let chain = thpatch::chain_with(
                |repo, id| thpatch::patch_at(get, format!("{}{id}/", thpatch::SERVER), repo, id),
                "lang_top",
                langs_only,
                &crate::Stdout,
            )
            .unwrap();
            if !langs_only {
                bases.insert(0, "aux".into());
            }
            assert_eq!(chain.into_iter().map(|p| p.id).collect::<Vec<_>>(), bases);
        }
    }

    fn replay_fetch_rounds<T>(
        fixture: &impl Fn(&str) -> Vec<u8>,
        job: impl Fn(&(dyn Fn(&str) -> Result<Vec<u8>> + Sync)) -> Result<T>,
    ) -> (Result<T>, usize) {
        let mut responses = BTreeMap::<String, Vec<u8>>::new();
        for round in 1..=thpatch::BROWSER_FETCH_ROUNDS {
            let pending = std::sync::Mutex::new(BTreeSet::new());
            let result = job(&|url| {
                if let Some(bytes) = responses.get(url) {
                    return Ok(bytes.clone());
                }
                crate::lock(&pending).insert(url.to_string());
                anyhow::bail!("GET {url}: not fetched yet");
            });
            let pending = pending.into_inner().unwrap();
            if pending.is_empty() {
                return (result, round);
            }
            responses.extend(pending.into_iter().map(|url| {
                let bytes = fixture(url.strip_prefix(thpatch::SERVER).unwrap());
                (url, bytes)
            }));
        }
        panic!("fixture exceeded the browser's fetch rounds");
    }

    #[test]
    fn browser_catalog_and_install_manifest_rounds_fit_at_language_bound() {
        let max = thpatch::MAX_LANGUAGE_LAYERS;
        for (layers, advertise_all) in [(max, false), (max + 1, false), (max + 1, true)] {
            let fixture = |path: &str| {
                if path == "repo.js" {
                    let ids = if advertise_all { 0..layers } else { 0..1 };
                    let patches: BTreeMap<_, _> =
                        ids.map(|n| (format!("lang_step-{n}"), "Test")).collect();
                    return serde_json::to_vec(&serde_json::json!({"patches": patches})).unwrap();
                }
                let (id, manifest) = path.split_once('/').unwrap();
                let (prefix, n) = id.rsplit_once('-').unwrap();
                let n: usize = n.parse().unwrap();
                assert!(
                    prefix != "aux" || n <= 8,
                    "requested an auxiliary patch past its depth cap"
                );
                if manifest == "files.js" {
                    return if prefix == "lang_step" && n + 1 == layers {
                        br#"{"th08/spells.js":7}"#.to_vec()
                    } else {
                        b"{}".to_vec()
                    };
                }
                let mut deps = Vec::new();
                if prefix == "lang_step" {
                    if n + 1 < layers {
                        deps.push(format!("{prefix}-{}", n + 1));
                    }
                    if n == 0 {
                        deps.push("aux-1".into());
                    }
                } else {
                    assert_eq!(prefix, "aux");
                    deps.push(format!("{prefix}-{}", n + 1));
                }
                serde_json::to_vec(&serde_json::json!({"dependencies": deps})).unwrap()
            };
            let (catalog, catalog_rounds) =
                replay_fetch_rounds(&fixture, |get| server_languages_with(get));
            let (chain, chain_rounds) = replay_fetch_rounds(&fixture, |get| {
                thpatch::chain_with(
                    |repo, id| {
                        thpatch::patch_at(get, format!("{}{id}/", thpatch::SERVER), repo, id)
                    },
                    "lang_step-0",
                    false,
                    &crate::Stdout,
                )
            });
            if layers == max {
                let rows = catalog.unwrap();
                assert_eq!(rows[0].base.len(), max - 1);
                let ids: Vec<_> = chain.unwrap().into_iter().map(|p| p.id).collect();
                let expected: Vec<_> = (1..max)
                    .rev()
                    .map(|n| format!("lang_step-{n}"))
                    .chain((1..=8).rev().map(|n| format!("aux-{n}")))
                    .chain(["lang_step-0".into()])
                    .collect();
                assert_eq!(ids, expected);
                assert_eq!(catalog_rounds, 1 + max + 1);
                assert_eq!(chain_rounds, max + 8 + 1);
            } else {
                assert!(format!("{:#}", catalog.unwrap_err()).contains("exceeds 24 layers"));
                let error = chain.err().expect("installer accepted too many layers");
                assert!(format!("{error:#}").contains("exceeds 24 layers"));
            }
        }
    }

    #[test]
    fn catalog_failures_require_a_complete_retry() {
        let fixture = |path: &str| -> &'static [u8] {
            match path {
                "repo.js" => {
                    br#"{"patches":{"lang_one":"One","lang_two":"Two","lang_three":"Three","lang_empty":"Empty"}}"#
                }
                "lang_one/files.js" => br#"{"th08/spells.js":7}"#,
                "lang_two/files.js" => br#"{"th08/data/title.png":11}"#,
                "lang_empty/files.js" => br#"{"th08/spells.js":null,"th07/spells.js":9}"#,
                "lang_three/patch.js" => {
                    br#"{"dependencies":["PookChang'e/fonts","thpatch/lang_base"]}"#
                }
                "lang_base/patch.js" => br#"{"dependencies":["lang_root"]}"#,
                "lang_root/files.js" => br#"{"th08/musiccmt.js":3}"#,
                "lang_three/files.js" | "lang_base/files.js" | "lang_root/patch.js"
                | "lang_one/patch.js" | "lang_two/patch.js" | "lang_empty/patch.js" => b"{}",
                _ => panic!("unexpected request for {path}"),
            }
        };

        for (path, replacement, reason) in [
            (
                "lang_one/files.js",
                Err("connection reset"),
                "connection reset",
            ),
            ("lang_two/files.js", Err("HTTP 404"), "HTTP 404"),
            ("lang_two/files.js", Ok("["), "files.js"),
            ("lang_empty/patch.js", Err("HTTP 404"), "HTTP 404"),
            (
                "lang_base/files.js",
                Err("HTTP 404"),
                "required by lang_three",
            ),
            (
                "lang_root/patch.js",
                Err("connection reset"),
                "required by lang_base",
            ),
            ("lang_root/patch.js", Ok("["), "required by lang_base"),
            (
                "lang_two/files.js",
                Ok(r#"{"th08/data/title.png":"invalid"}"#),
                "invalid CRC",
            ),
            (
                "lang_three/patch.js",
                Err("connection reset"),
                "connection reset",
            ),
            ("lang_three/patch.js", Ok("{"), "patch.js"),
            (
                "lang_three/patch.js",
                Ok(r#"{"dependencies":"thpatch/lang_one"}"#),
                "dependencies must be an array",
            ),
        ] {
            let read = |fail: bool| {
                server_languages_with(|url| {
                    let request = url.strip_prefix(thpatch::SERVER).unwrap();
                    if fail && request == path {
                        return replacement
                            .map(|body| body.as_bytes().to_vec())
                            .map_err(anyhow::Error::msg);
                    }
                    Ok(fixture(request).to_vec())
                })
            };
            let error = format!("{:#}", read(true).unwrap_err());
            let (id, file) = path.split_once('/').unwrap();
            assert!(
                error.contains(id) && error.contains(file) && error.contains(reason),
                "{error}"
            );

            let rows = read(false).unwrap();
            assert_eq!(
                rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
                ["lang_one", "lang_three", "lang_two"]
            );
            assert_eq!(rows[1].base, ["lang_base", "lang_root"]);
            assert_eq!((rows[1].text_files, rows[1].chain_files), (0, 1));
            assert_eq!(rows[2].images, 1);
        }
    }

    #[test]
    fn ids_and_estimate() {
        assert_eq!(lang_id("pt-br").unwrap(), "lang_pt-br");
        assert_eq!(lang_id("lang_ru").unwrap(), "lang_ru");
        assert!(lang_id("../x").is_err());
        let l = ServerLang {
            id: "lang_en-gb".into(),
            title: String::new(),
            base: vec!["lang_en".into()],
            text_files: TEXT_FILES,
            chain_files: TEXT_FILES,
            images: 0,
            revision: String::new(),
        };
        assert_eq!((l.code(), l.estimate()), ("en-gb", 100.0));
        assert!(thpatch::is_th08_text("th08/spells.js") && !thpatch::is_th08_text("stringdefs.js"));
    }

    #[test]
    fn remove_needs_a_pack() {
        let d = std::env::temp_dir().join(format!("th08-thcrap-rm-{}", std::process::id()));
        let p = packs_dir(&d).join("lang_xx");
        std::fs::create_dir_all(&p).unwrap();
        assert!(remove("xx", &d).is_err());
        std::fs::write(p.join("pack.toml"), "id = \"lang_xx\"\n").unwrap();
        std::fs::create_dir_all(cache_dir(&d).join("lang_xx/r")).unwrap();
        remove("xx", &d).unwrap();
        assert!(!p.exists() && !cache_dir(&d).join("lang_xx").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }
}

//! Android file-picker imports of presentation packs and local thcrap translations.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use anyhow::{Context, Result, ensure};
use th08_thcrap::{Progress, build, thpatch};

use super::{Data, Manager, Outcome, lock};
use crate::packs;

impl Manager {
    pub(super) fn import_zip(&self, file: File, data: Option<Data>) -> bool {
        let config = self.config.clone();
        self.spawn("ZIP", move |r| {
            let tmp = config.join(".translation-import");
            let result = install(&tmp, &config, file, data, r);
            let _ = fs::remove_dir_all(&tmp);
            Some(match result {
                Ok(lang) => {
                    lock(&r.state).generation += 1;
                    Outcome::Imported { lang }
                }
                Err(e) => Outcome::Failed {
                    lang: "ZIP".into(),
                    error: format!("{e:#}"),
                },
            })
        })
    }
}

fn install(
    tmp: &Path,
    config: &Path,
    file: File,
    data: Option<Data>,
    progress: &dyn Progress,
) -> Result<String> {
    const LIMIT: u64 = 128 << 20;
    if tmp.exists() {
        fs::remove_dir_all(tmp)?;
    }
    fs::create_dir_all(tmp)?;
    let zip = tmp.join("input.zip");
    let size = io::copy(&mut file.take(LIMIT + 1), &mut File::create(&zip)?)?;
    ensure!(size <= LIMIT, "ZIP exceeds 128 MiB");
    let mut files = packs::read_zip_capped(File::open(zip)?, LIMIT, 8192)?;
    ensure!(!files.is_empty(), "Empty ZIP");
    let folder = files[0]
        .0
        .split_once('/')
        .map(|(dir, _)| dir.to_owned())
        .filter(|dir| {
            let prefix = format!("{dir}/");
            files.iter().all(|(name, _)| name.starts_with(&prefix))
        });
    for (name, _) in &mut files {
        ensure!(safe_path(name), "Invalid ZIP path: {name}");
        if let Some(dir) = &folder {
            name.drain(..=dir.len());
        }
    }
    let out = tmp.join("pack");
    let code = if files.iter().any(|(name, _)| name == "pack.toml") {
        let pack = packs::mount(&files, "")?;
        ensure!(
            !pack.text.db.is_empty() || !pack.overlay.is_empty(),
            "No translations or images"
        );
        ensure!(pack.warnings.is_empty(), "{}", pack.warnings[0]);
        unpack(&out, files)?;
        pack.language
    } else {
        let meta = files
            .iter()
            .find(|(name, _)| name == "patch.js")
            .and_then(|(_, b)| serde_json::from_slice::<serde_json::Value>(b).ok());
        let id = folder
            .as_deref()
            .filter(|s| thpatch::valid_lang(s))
            .or_else(|| meta.as_ref()?["id"].as_str())
            .filter(|s| thpatch::valid_lang(s))
            .context("Expected pack.toml or a thcrap lang_xx folder")?;
        let title = meta
            .as_ref()
            .and_then(|v| v["title"].as_str())
            .unwrap_or(id);
        let source = tmp.join("repo").join(id);
        files.retain(|(name, _)| name != "SOURCE.txt");
        unpack(&source, files)?;
        let vanilla = data
            .context("Import game files before converting a thcrap translation")?
            .vanilla()?;
        let mut fonts = thpatch::local_fonts(&source);
        fonts.decls.retain(|d| safe_path(&d.name));
        let built = build::build_pack(
            id,
            title,
            &[source],
            &fonts,
            &vanilla,
            &out,
            build::Options::default(),
            progress,
        )?;
        ensure!(
            built.texts + built.images > 0,
            "No TH08 translations or images"
        );
        let manifest: toml::Table = fs::read_to_string(out.join("pack.toml"))?.parse()?;
        let code = id.strip_prefix("lang_").context("Missing language")?;
        ensure!(
            manifest.get("language").and_then(toml::Value::as_str) == Some(code),
            "Unexpected translation language"
        );
        code.to_owned()
    };
    ensure!(
        crate::settings::is_lang_code(&code) && !matches!(code.as_str(), "ja" | "follow"),
        "Invalid translation language"
    );
    let packs = config.join("packs");
    fs::create_dir_all(&packs)?;
    let dst = packs.join(format!("lang_{code}"));
    ensure!(
        !dst.exists(),
        "{code} is already installed. Remove it before importing another copy."
    );
    fs::rename(out, dst)?;
    Ok(code)
}

fn safe_path(name: &str) -> bool {
    !name.contains([':', '\\', '\0'])
        && name
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.'))
}

fn unpack(dir: &Path, files: Vec<(String, Vec<u8>)>) -> Result<()> {
    for (name, bytes) in files {
        use std::io::Write as _;
        let path = dir.join(name);
        fs::create_dir_all(path.parent().context("Missing ZIP directory")?)?;
        File::create_new(path)?.write_all(&bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translations::tests::wait;

    #[test]
    fn zip_import_is_checked_before_publication() {
        let config = std::env::temp_dir().join(format!("th08-local-{}", std::process::id()));
        let _ = fs::remove_dir_all(&config);
        fs::create_dir_all(&config).unwrap();
        let m = Manager::new(&config, || {});
        let import = |files: &[(&str, &str)], data| {
            let entries = files
                .iter()
                .map(|(n, b)| (n.to_string(), b.as_bytes().to_vec()))
                .collect::<Vec<_>>();
            let path = config.join("picked.zip");
            fs::write(&path, packs::write_zip(&entries).unwrap()).unwrap();
            assert!(m.import_zip(File::open(path).unwrap(), data));
            let out = wait(&m).outcome.unwrap();
            assert!(!config.join(".translation-import").exists());
            out
        };
        let manifest = ("pack.toml", "language = 'pt-br'");
        let text = ("text/test.json", r#"{"example":"first"}"#);
        for bad in [
            vec![manifest, ("text/test.json", "{")],
            vec![manifest, text, ("../overwrite", "bad")],
            vec![("pack.toml", "language = '../other'"), text],
            vec![("pack.toml", "language = 'ja'"), text],
            vec![("pack.toml", "language = 'en'\nclass = 'logic'"), text],
            vec![("lang_de/th08/spells.js", "{}")],
        ] {
            assert!(matches!(import(&bad, None), Outcome::Failed { .. }));
            assert!(packs::installed(None, Some(&config)).is_empty());
        }
        assert_eq!(
            import(&[manifest, text], None),
            Outcome::Imported {
                lang: "pt-br".into()
            }
        );
        let replace = [manifest, ("text/test.json", r#"{"example":"second"}"#)];
        assert!(matches!(import(&replace, None), Outcome::Failed { .. }));
        assert_eq!(
            fs::read_to_string(config.join("packs/lang_pt-br/text/test.json")).unwrap(),
            text.1
        );
        let data = Data::Bytes {
            name: "th08.dat".into(),
            bytes: th08_formats::archive::pack(&[("test", b"test")]),
        };
        let result = import(&[("lang_de/th08/spells.js", r#"{"0":"Test"}"#)], Some(data));
        assert_eq!(result, Outcome::Imported { lang: "de".into() });
        let installed = packs::installed(None, Some(&config));
        assert_eq!(installed.len(), 2);
        for p in installed {
            assert!(p.managed);
            let pack = packs::mount(&packs::read_files(&p.path).unwrap(), "").unwrap();
            assert!(!pack.text.db.is_empty());
            th08_thcrap::manage::remove(&p.language, &config).unwrap();
        }
        fs::remove_dir_all(config).unwrap();
    }
}

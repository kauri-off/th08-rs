//! Android APK through Gradle: libth08.so per ABI, the settings schema, optional stored game assets, signing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::assets::Game;
use crate::util::{self, BuildVersion, LocalEnv};
use crate::{Abi, Channel, DistArgs};

fn sdk() -> PathBuf {
    std::env::var_os("ANDROID_SDK")
        .or_else(|| std::env::var_os("ANDROID_HOME"))
        .map_or_else(
            || {
                PathBuf::from(std::env::var("HOME").unwrap_or_default())
                    .join(".local/share/android-sdk/Sdk")
            },
            PathBuf::from,
        )
}

fn newest(dir: &Path) -> Result<PathBuf> {
    let mut v: Vec<_> = fs::read_dir(dir)
        .with_context(|| format!("no {}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .collect();
    // build-tools are named N.N.N: sort numerically by component.
    v.sort_by_key(|p| {
        p.file_name().map(|n| {
            n.to_string_lossy()
                .split(['.', '-'])
                .map(|c| c.parse::<u32>().unwrap_or(0))
                .collect::<Vec<_>>()
        })
    });
    v.pop().with_context(|| format!("empty {}", dir.display()))
}

pub fn apk(
    a: &DistArgs,
    local: &LocalEnv,
    out: &Path,
    game: Option<&Game>,
    ver: &BuildVersion,
) -> Result<()> {
    let root = util::root();
    let sdk = sdk();
    let abis: Vec<&str> = if a.abi.is_empty() {
        vec!["arm64-v8a"]
    } else {
        a.abi.iter().map(|x| abi_name(*x)).collect()
    };
    // Without a personal key the contributor default is the debug channel; with one, dev.
    let channel = a.channel.unwrap_or(
        if !a.debug_key && (a.keystore.is_some() || local.get("TH08_KEYSTORE_PROPS").is_some()) {
            Channel::Dev
        } else {
            Channel::Debug
        },
    );
    let props = match channel {
        Channel::Debug if a.keystore.is_some() => {
            bail!("--channel debug signs with the throwaway key, not --keystore")
        }
        Channel::Debug => None,
        _ if a.debug_key => bail!("--debug-key is for --channel debug"),
        // The release key must be chosen explicitly: a local fallback key could not update the published APK.
        Channel::Release => Some(a.keystore.clone().context(
            "--channel release needs --keystore PROPS (TH08_KEYSTORE_PROPS is not used)",
        )?),
        Channel::Dev => Some(
            a.keystore
                .clone()
                .or_else(|| local.get("TH08_KEYSTORE_PROPS"))
                .context("--channel dev needs --keystore PROPS (or TH08_KEYSTORE_PROPS)")?,
        ),
    };
    let mut args = vec![
        format!("-Pth08.abis={}", abis.join(",")),
        format!(
            "-Pth08.minSdk={}",
            std::env::var("TH08_ANDROID_MIN_SDK").unwrap_or_else(|_| "26".into())
        ),
        format!(
            "-Pth08.profile={}",
            std::env::var("TH08_ANDROID_PROFILE").unwrap_or_else(|_| util::PROFILE.into())
        ),
        format!("-Pth08.channel={}", channel.name()),
        format!("-Pth08.versionCode={}", ver.code),
        format!("-Pth08.versionName={}", ver.name),
    ];
    if let Some(p) = &props {
        if !p.is_file() {
            bail!("no keystore properties file {}", p.display());
        }
        // Only the path goes to Gradle; it reads the passwords itself (build.gradle.kts keyConfig).
        args.push(format!("-Pth08.keystore={}", util::absolute(p).display()));
    }
    // Gradle's GameData takes the .pak pair when the folder has both, else the .dat pair (build.gradle.kts gameFiles).
    if let Some(g) = game {
        args.push(format!("-Pth08.data={}", g.dir.display()));
        // Translation packs: assets/packs/lang_xx, copied into the app's pack folder by the launcher.
        if let Some(p) = &g.packs_dir {
            args.push(format!("-Pth08.packs={}", p.display()));
            args.push(format!("-Pth08.packIds={}", g.packs.join(",")));
        }
    }
    // The debug channel is Gradle's debuggable, unminified build type.
    let variant = match channel {
        Channel::Debug => "debug",
        Channel::Release | Channel::Dev => "release",
    };
    fs::create_dir_all(root.join("target/android"))?;
    let lock = fs::File::create(root.join("target/android/gradle.lock"))?;
    lock.lock()?;
    let task = format!("assemble{}{}", variant[..1].to_uppercase(), &variant[1..]);
    util::run(
        Command::new(root.join("android").join(if cfg!(windows) {
            "gradlew.bat"
        } else {
            "gradlew"
        }))
        .current_dir(&root)
        .env("ANDROID_HOME", &sdk)
        .args([
            "--no-daemon",
            "--console=plain",
            "-q",
            "-p",
            "android",
            &task,
        ])
        .args(&args),
    )?;
    let built = root.join(format!(
        "android/app/build/outputs/apk/{variant}/app-{variant}.apk"
    ));
    if let Some(d) = out.parent() {
        fs::create_dir_all(d)?;
    }
    util::copy(&built, out)?;
    util::run(
        Command::new(newest(&sdk.join("build-tools"))?.join("apksigner"))
            .arg("verify")
            .arg(out),
    )
}

fn abi_name(a: Abi) -> &'static str {
    match a {
        Abi::Arm64V8a => "arm64-v8a",
        Abi::X86_64 => "x86_64",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `configChanges` flags of attrs_manifest.xml, compileSdk 36.
    const CONFIG_CHANGES: [&str; 19] = [
        "mcc",
        "mnc",
        "locale",
        "touchscreen",
        "keyboard",
        "keyboardHidden",
        "navigation",
        "orientation",
        "screenLayout",
        "uiMode",
        "screenSize",
        "smallestScreenSize",
        "density",
        "layoutDirection",
        "colorMode",
        "grammaticalGender",
        "fontScale",
        "fontWeightAdjustment",
        "assetsPaths",
    ];

    fn repo_file(path: &str) -> String {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        fs::read_to_string(root.join(path)).unwrap()
    }

    fn after<'a>(text: &'a str, mark: &str) -> &'a str {
        let at = text.find(mark).unwrap_or_else(|| panic!("no {mark}"));
        &text[at + mark.len()..]
    }

    #[test]
    fn game_activity_handles_known_config_changes() {
        let manifest = repo_file("android/app/src/main/AndroidManifest.xml");
        let game = after(&manifest, "android:name=\".GameActivity\"");
        let declared = after(game, "android:configChanges=\"");
        let declared: Vec<_> = declared[..declared.find('"').unwrap()].split('|').collect();
        assert!(!declared.contains(&"resourcesUnused"));
        let missing: Vec<_> = CONFIG_CHANGES
            .iter()
            .filter(|f| !declared.contains(f))
            .collect();
        assert!(
            missing.is_empty(),
            "GameActivity would relaunch on {missing:?}"
        );
    }

    #[test]
    fn config_change_list_matches_the_sdk() {
        let home = std::env::var("HOME").unwrap_or_default();
        let sdk = std::env::var("ANDROID_SDK")
            .or_else(|_| std::env::var("ANDROID_HOME"))
            .unwrap_or(format!("{home}/.local/share/android-sdk/Sdk"));
        let Ok(attrs) = fs::read_to_string(format!(
            "{sdk}/platforms/android-36/data/res/values/attrs_manifest.xml"
        )) else {
            eprintln!("skipped: config_change_list_matches_the_sdk: no android-36 platform");
            return;
        };
        let block = after(&attrs, "<attr name=\"configChanges\">");
        let block = &block[..block.find("</attr>").unwrap()];
        let mut sdk_flags: Vec<_> = block
            .split("<flag name=\"")
            .skip(1)
            .map(|f| &f[..f.find('"').unwrap()])
            .filter(|flag| *flag != "resourcesUnused")
            .collect();
        let mut ours = CONFIG_CHANGES.to_vec();
        sdk_flags.sort_unstable();
        ours.sort_unstable();
        assert_eq!(sdk_flags, ours);
    }

    #[test]
    fn game_process_never_ends_through_libc_exit() {
        let lib = repo_file("src/lib.rs");
        let main = after(&lib, "fn android_main(");
        let main = &main[..main.find("fn launch_once").unwrap()];
        assert!(
            !main.contains("process::exit"),
            "exit() aborts in hwuiTask; use end_game_process"
        );
    }
}

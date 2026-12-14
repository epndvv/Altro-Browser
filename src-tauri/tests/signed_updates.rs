use serde_json::{json, Value};
use std::{env, fs, path::PathBuf, time::Duration};
use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri_plugin_updater::{Error, UpdaterExt};

// Verify locally before publication. In verify-live mode also check what
// previous clients receive from GitHub. Neither mode launches the installer.
#[test]
#[ignore = "requires both signed Windows release artifacts"]
fn signed_windows_updates() {
    let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let tag = env::var("ALTRO_RELEASE_TAG").unwrap_or_else(|_| format!("v{version}"));
    let dir = env::var_os("ALTRO_UPDATE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("target/updates/{tag}")));
    let feed: Value = serde_json::from_slice(&fs::read(dir.join("latest.json")).unwrap()).unwrap();
    assert_eq!(config["version"], version);
    assert_eq!(feed["version"], version);
    assert!(feed.get("url").is_none() && feed.get("signature").is_none());
    let settings = &config["plugins"]["updater"];
    assert_eq!(settings["requireSignedVersion"], true);
    let base = settings["endpoints"][0]
        .as_str()
        .unwrap()
        .strip_suffix("/latest/download/latest.json")
        .unwrap();
    let mut context = mock_context(noop_assets());
    context.package_info_mut().version = "0.0.0".parse().unwrap();
    context
        .config_mut()
        .plugins
        .0
        .insert("updater".into(), settings.clone());
    let app = mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .unwrap();

    for (channel, file) in [
        ("nsis", format!("AltroBrowser_{version}_x64-setup.exe")),
        ("wizard", "AltroSetup.exe".to_owned()),
    ] {
        let target = format!("windows-x86_64-{channel}");
        let client = app
            .updater_builder()
            .target(&target)
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap();
        let update = client.restore_update(feed.clone()).unwrap().unwrap();
        assert_eq!(
            update.download_url.as_str(),
            format!("{base}/download/{tag}/{file}")
        );
        assert_eq!(
            update.signature,
            fs::read_to_string(dir.join(format!("{file}.sig")))
                .unwrap()
                .trim()
        );
        let mut bytes = fs::read(dir.join(&file)).unwrap();
        update.verify(&bytes).unwrap();
        if env::var("ALTRO_VERIFY_LIVE").as_deref() == Ok("1") {
            tauri::async_runtime::block_on(async {
                let live = client.check().await.unwrap().expect("No published update");
                assert_eq!(live.raw_json, feed);
                let downloaded = live.download(|_, _| {}, || {}).await.unwrap();
                assert!(
                    downloaded == bytes,
                    "Published {file} does not match local package"
                );
                println!("Downloaded and verified {target} from GitHub");
            });
        }

        let mut changed = feed.clone();
        changed["version"] = json!(format!("{version}-other"));
        let wrong_version = client.restore_update(changed).unwrap().unwrap();
        assert!(matches!(
            wrong_version.verify(&bytes),
            Err(Error::SignedVersionMismatch { .. })
        ));
        bytes[0] ^= 1;
        assert!(update.verify(&bytes).is_err());
        let mut missing = feed.clone();
        missing["platforms"]
            .as_object_mut()
            .unwrap()
            .remove(&target);
        assert!(client.restore_update(missing).is_err());
        println!(
            "Verified {target} {version} and rejected altered package, version and missing channel"
        );
    }
}

fn main() {
    tauri_build::build();
    #[cfg(windows)]
    build_filters();

    // tauri-build добавляет манифест для приложения, но не для test-harness.
    // Без Common Controls v6 тестовый exe падает на импорте TaskDialogIndirect.
    #[cfg(target_os = "windows")]
    println!(
        "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
    );
}

// Ship compiled snapshots so the first tab is protected even on an offline start.
#[cfg(windows)]
fn build_filters() {
    use std::{env, fs, io::Read, path::PathBuf};
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (name, lists) in [
        ("ads", &["easylist", "ruadlist"][..]),
        ("privacy", &["easyprivacy"][..]),
    ] {
        let mut set = adblock::FilterSet::new(false);
        for list in lists {
            let path = format!("filters/{list}.txt.gz");
            println!("cargo:rerun-if-changed={path}");
            let mut text = String::new();
            flate2::read::GzDecoder::new(fs::File::open(path).unwrap())
                .read_to_string(&mut text)
                .unwrap();
            let version = text
                .lines()
                .find_map(|s| s.strip_prefix("! Version: "))
                .unwrap();
            println!("cargo:rustc-env=VERSION_{list}={version}");
            set.add_filter_list(text, Default::default());
        }
        if name == "ads" {
            println!("cargo:rerun-if-changed=filters/youtube.txt");
            set.add_filter_list(include_str!("filters/youtube.txt").to_owned(), Default::default());
        }
        let bytes = adblock::Engine::new_with_filter_set(set).serialize();
        let packed = lz4_flex::block::compress_prepend_size(&bytes);
        fs::write(out.join(format!("{name}.dat.lz4")), packed).unwrap();
    }
}

fn main() {
    tauri_build::build();

    // tauri-build добавляет манифест для приложения, но не для test-harness.
    // Без Common Controls v6 тестовый exe падает на импорте TaskDialogIndirect.
    #[cfg(target_os = "windows")]
    println!(
        "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
    );
}

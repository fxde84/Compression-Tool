fn main() {
    #[cfg(all(windows, feature = "desktop"))]
    {
        let version = std::env::var("DEP_FX_VERSION_VERSION").expect("Missing core version");
        let mut config: serde_json::Value = std::env::var("TAURI_CONFIG")
            .map(|value| serde_json::from_str(&value).expect("Invalid TAURI_CONFIG"))
            .unwrap_or_else(|_| serde_json::json!({}));
        config["version"] = version.into();
        // Both the Windows resources and generate_context! use the same override.
        // SAFETY: this build script runs on Windows in its own process.
        unsafe { std::env::set_var("TAURI_CONFIG", config.to_string()) };
        println!("cargo:rustc-env=TAURI_CONFIG={config}");
        tauri_build::build();
    }
}

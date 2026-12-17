fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=icons/icon.ico");
        let mut res = winresource::WindowsResource::new();
        if cfg!(target_env = "gnu") {
            // GNU windres splits unquoted spaces in `-I <CARGO_MANIFEST_DIR>` when invoking cc1.
            // Stage the icon in OUT_DIR so resource compilation works in paths containing spaces.
            let out_dir = std::path::PathBuf::from(
                std::env::var("OUT_DIR").expect("OUT_DIR not set"),
            );
            std::fs::copy("icons/icon.ico", out_dir.join("icon.ico"))
                .expect("failed to stage icons/icon.ico into OUT_DIR");
            std::env::set_var("CARGO_MANIFEST_DIR", &out_dir);
            res.set_icon("icon.ico");
        } else {
            res.set_icon("icons/icon.ico");
        }
        res.compile()
            .expect("failed to compile Windows PE version/icon resource");
    }
}

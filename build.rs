fn main() {
    #[cfg(target_os = "windows")]
    {
        println!("cargo:rerun-if-changed=icons/icon.ico");
        let mut res = winresource::WindowsResource::new();
        if cfg!(target_env = "gnu") {
            // GNU windres splits unquoted spaces in `-I <CARGO_MANIFEST_DIR>` when invoking cc1.
            // Stage the icon in a space-free temp dir so resource compilation works in paths containing spaces.
            let stage_dir = std::env::temp_dir().join("klip-winres");
            std::fs::create_dir_all(&stage_dir)
                .expect("failed to create klip-winres staging directory");
            std::fs::copy("icons/icon.ico", stage_dir.join("icon.ico"))
                .expect("failed to stage icons/icon.ico into klip-winres");
            std::env::set_var("CARGO_MANIFEST_DIR", &stage_dir);
            res.set_icon("icon.ico");
        } else {
            res.set_icon("icons/icon.ico");
        }
        res.compile()
            .expect("failed to compile Windows PE version/icon resource");
    }
}

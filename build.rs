fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        embed_manifest::embed_manifest(embed_manifest::new_manifest("ThatGameLauncher"))
            .expect("unable to embed application manifest");
    }
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("logo.ico");
        res.compile()
            .expect("unable to compile Windows icon resource");
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=logo.ico");
    println!("cargo:rerun-if-changed=logo.png");
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/failand.ico");

    #[cfg(windows)]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            let mut res = winresource::WindowsResource::new();
            res.set_icon_with_id("assets/failand.ico", "1");
            res.set("CompanyName", "Failand");
            res.set("ProductName", "Failand");
            res.set("FileDescription", "Failand - Dynamic Island & Living Notch");
            res.set("LegalCopyright", "Copyright (c) Failand");
            res.set("OriginalFilename", "failand.exe");
            res.set("InternalName", "failand");
            res.compile().expect("Failed to compile Windows resources");
        }
    }
}

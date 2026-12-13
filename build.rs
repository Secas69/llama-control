fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("llama_control.ico");
        res.set("FileDescription", "Llama Control – Steuerung fuer llama.cpp");
        res.set("ProductName", "Llama Control");
        if let Err(e) = res.compile() {
            println!("cargo:warning=Icon nicht eingebettet: {e}");
        }
    }
}

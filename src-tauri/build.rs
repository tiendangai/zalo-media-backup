fn main() {
    println!("cargo:rerun-if-changed=google-client.json");
    let json = std::fs::read_to_string("google-client.json").unwrap_or_else(|_| "{}".into());
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("google-client.json");
    std::fs::write(out, json).unwrap();
    tauri_build::build()
}

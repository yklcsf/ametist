fn main() {
    println!("cargo:rerun-if-changed=shim");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file("shim/shim.cpp")
        // whisper.cpp's own headers, not ours to tidy up.
        .flag("/external:Ishim/include")
        .flag("/external:W0")
        .compile("shim");
}

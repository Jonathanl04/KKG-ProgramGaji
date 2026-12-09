fn main() {
    println!("cargo:rerun-if-changed=assets/program-gaji-kkg.res");
    if std::env::var("TARGET").unwrap().ends_with("-windows-msvc") {
        println!("cargo:rustc-link-arg-bin=program-gaji=assets/program-gaji-kkg.res");
    }
}

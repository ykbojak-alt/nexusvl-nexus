//! Swift / Kotlin : `cargo run -p nexusvl-mobile --features bindgen --bin uniffi-bindgen -- generate --library <> --language swift --out-dir <>`
//! (scripts/mobile/build-rust-*.sh ). 
fn main() {
    uniffi::uniffi_bindgen_main()
}

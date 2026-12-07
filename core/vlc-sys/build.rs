//! Links the pinned prebuilt libvlc staged by `engine/fetch.py`.
//!
//! The bindings themselves are committed in `src/bindings.rs`: builds never
//! need libclang. `cargo build -p vlc-sys --features regen` rewrites them from
//! `include/vlc`.

use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=LIBVLC_DIR");

    #[cfg(feature = "regen")]
    regen();

    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap();
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let target = env::var("TARGET").unwrap();

    let dist = || {
        env::var_os("LIBVLC_DIR")
            .map(PathBuf::from)
            .expect("vlc-sys: LIBVLC_DIR is unset; build from core/ so .cargo/config.toml applies")
    };

    if os == "ios" {
        // VLCKit's xcframework: libvlc and its plugins are inside the
        // VLCKit framework, which exports the libvlc C API.
        let slice = if target.ends_with("-sim") {
            "ios-arm64_x86_64-simulator"
        } else {
            "ios-arm64"
        };
        let framework_dir = dist().join("ios").join("VLCKit.xcframework").join(slice);
        if !framework_dir
            .join("VLCKit.framework")
            .join("VLCKit")
            .exists()
        {
            panic!(
                "vlc-sys: {} has no VLCKit.framework; run `python engine/fetch.py ios` from the repo root",
                framework_dir.display()
            );
        }
        println!(
            "cargo:rerun-if-changed={}",
            dist().join("ios").join("PIN").display()
        );
        println!(
            "cargo:rustc-link-search=framework={}",
            framework_dir.display()
        );
        println!("cargo:rustc-link-lib=framework=VLCKit");
        println!("cargo:lib_dir={}", framework_dir.display());
        return;
    }

    // (staged platform, file the linker reads, library name)
    let (platform, link_file, link_name) = match (os.as_str(), target_env.as_str(), arch.as_str()) {
        ("windows", "msvc", "x86_64") => ("win64", "libvlc.lib", "libvlc"),
        ("android", _, "aarch64") => ("android-arm64-v8a", "libvlc.so", "vlc"),
        ("android", _, "x86_64") => ("android-x86_64", "libvlc.so", "vlc"),
        ("macos", _, "aarch64") => ("macos-arm64", "libvlc.dylib", "vlc"),
        _ => panic!("vlc-sys: no pinned libvlc for target {target} yet (see engine/libvlc.toml)"),
    };

    let dist = dist();
    let lib_dir = dist.join(platform).join("lib");
    if !lib_dir.join(link_file).exists() {
        panic!(
            "vlc-sys: {} has no {link_file}; run `python engine/fetch.py {platform}` from the repo root",
            lib_dir.display()
        );
    }
    println!(
        "cargo:rerun-if-changed={}",
        dist.join(platform).join("PIN").display()
    );
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=dylib={link_name}");
    // Lets dependents (core/ffi's packaging) find the staged libraries.
    println!("cargo:lib_dir={}", lib_dir.display());
}

#[cfg(feature = "regen")]
fn regen() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let include = manifest.join("include");
    println!("cargo:rerun-if-changed={}", include.display());

    let bindings = bindgen::Builder::default()
        .header(include.join("vlc").join("vlc.h").to_string_lossy())
        .clang_arg(format!("-I{}", include.display()))
        .allowlist_function("libvlc_.*")
        .allowlist_type("libvlc_.*")
        .allowlist_var("LIBVLC_.*")
        // libvlc_log_cb takes a va_list, whose type differs per target, and
        // libvlc_log_set_file takes a FILE* from libvlc's own C runtime.
        // Logging gets a per-target binding later.
        .blocklist_function("libvlc_log_set")
        .blocklist_function("libvlc_log_set_file")
        .blocklist_type("libvlc_log_cb")
        .blocklist_type("va_list|FILE|_iobuf")
        // Newtype enums: a value added by a newer libvlc is not undefined behaviour.
        .default_enum_style(bindgen::EnumVariation::NewType {
            is_bitfield: false,
            is_global: false,
        })
        .bitfield_enum("libvlc_capability_t")
        // One file serves 64-bit and 32-bit ABIs: no layout assertions.
        .layout_tests(false)
        .size_t_is_usize(true)
        .use_core()
        .merge_extern_blocks(true)
        .sort_semantically(true)
        .generate()
        .expect("vlc-sys: bindgen failed");

    let out = manifest.join("src").join("bindings.rs");
    bindings
        .write_to_file(&out)
        .expect("vlc-sys: cannot write src/bindings.rs");
    println!("cargo:warning=vlc-sys: regenerated {}", out.display());
}

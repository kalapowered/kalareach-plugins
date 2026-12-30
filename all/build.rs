// SPDX-License-Identifier: Apache-2.0

//! Lists the manifests: `programs/<id>.toml` for a program that needs no code, and `<id>/<id>.toml`
//! beside the code of the others. For a release, KR_PLUGINS names a folder with what isn't in these
//! sources: the modules of those with code, which `../build.sh` made, and the number of the set in
//! `SERIAL`. This never builds a module itself.

use flate2::{Compression, write::ZlibEncoder};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let plugins = Path::new("..").canonicalize().unwrap();
    let programs = plugins.join("programs");
    println!("cargo::rerun-if-changed={}", programs.display());
    let mut files = inside(&programs);
    files.retain(|path| ends(path, "toml"));
    let mut coded = Vec::new();
    for folder in inside(&plugins) {
        let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
        let own = folder.join(&id).with_extension("toml");
        println!("cargo::rerun-if-changed={}", own.display());
        if folder.join("Cargo.toml").is_file() && own.is_file() {
            files.push(own);
            coded.push(id);
        }
    }
    files.sort_by_key(|path| stem(path).to_owned());
    let mut code = String::from("pub const MANIFESTS: &[(&str, &str)] = &[\n");
    for path in &files {
        writeln!(code, "    ({:?}, include_str!({path:?})),", stem(path)).unwrap();
    }
    code.push_str("];\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("manifests.rs"), code).unwrap();
    released(&coded, &out);
}

/// What a release has: its number, and one module for each plugin that is code and no other, packed.
fn released(coded: &[String], out: &Path) {
    println!("cargo::rerun-if-env-changed=KR_PLUGINS");
    println!("cargo::rustc-check-cfg=cfg(modules)");
    let mut code = String::from("const MODULES: &[(&str, &[u8])] = &[\n");
    let mut serial: Option<u64> = None;
    if let Some(folder) = std::env::var_os("KR_PLUGINS").map(PathBuf::from) {
        println!("cargo::rustc-cfg=modules");
        println!("cargo::rerun-if-changed={}", folder.display());
        assert!(folder.is_absolute(), "KR_PLUGINS has to be a whole path");
        let mut files = inside(&folder);
        files.retain(|path| ends(path, "wasm"));
        let there: Vec<&str> = files.iter().map(|path| stem(path)).collect();
        assert_eq!(there, coded, "the plugins in KR_PLUGINS aren't those of these sources");
        let number = std::fs::read_to_string(folder.join("SERIAL")).expect("the set has a number");
        serial = Some(number.trim().parse().unwrap());
        for path in &files {
            let mut packed = ZlibEncoder::new(Vec::new(), Compression::best());
            packed.write_all(&std::fs::read(path).unwrap()).unwrap();
            let to = out.join(stem(path)).with_extension("wasm.z");
            std::fs::write(&to, packed.finish().unwrap()).unwrap();
            writeln!(code, "    ({:?}, include_bytes!({to:?})),", stem(path)).unwrap();
        }
    }
    writeln!(code, "];\npub const SERIAL: Option<u64> = {serial:?};").unwrap();
    std::fs::write(out.join("modules.rs"), code).unwrap();
}

/// What is in a folder, by name.
fn inside(folder: &Path) -> Vec<PathBuf> {
    let there = std::fs::read_dir(folder);
    let there = there.unwrap_or_else(|why| panic!("{}: {why}", folder.display()));
    let mut files: Vec<PathBuf> = there.map(|entry| entry.unwrap().path()).collect();
    files.sort_by_key(|path| stem(path).to_owned());
    files
}

fn ends(path: &Path, with: &str) -> bool {
    path.extension().is_some_and(|end| end == with)
}

fn stem(path: &Path) -> &str {
    path.file_stem().unwrap().to_str().unwrap()
}

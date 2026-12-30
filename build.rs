// SPDX-License-Identifier: Apache-2.0

//! Lists the programs that need no code: `programs/<id>.toml`. For a release, KR_PLUGINS names a folder
//! with what isn't in these sources: the modules of the plugins with code, which `build.sh` made, and the
//! number of the set in `SERIAL`. This never builds a module itself.

use flate2::{Compression, write::ZlibEncoder};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let programs = Path::new(env!("CARGO_MANIFEST_DIR")).join("programs");
    println!("cargo::rerun-if-changed={}", programs.display());
    let mut code = String::from("const PROGRAMS: &[(&str, &str)] = &[\n");
    for path in inside(&programs, "toml") {
        writeln!(code, "    ({:?}, include_str!({path:?})),", stem(&path)).unwrap();
    }
    code.push_str("];\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("programs.rs"), code).unwrap();
    released(&out);
}

/// What a release has: its number, and the modules, packed.
fn released(out: &Path) {
    println!("cargo::rerun-if-env-changed=KR_PLUGINS");
    println!("cargo::rustc-check-cfg=cfg(modules)");
    let mut code = String::from("const MODULES: &[(&str, &[u8])] = &[\n");
    let mut serial: Option<u64> = None;
    if let Some(folder) = std::env::var_os("KR_PLUGINS").map(PathBuf::from) {
        println!("cargo::rustc-cfg=modules");
        println!("cargo::rerun-if-changed={}", folder.display());
        assert!(folder.is_absolute(), "KR_PLUGINS has to be a whole path");
        let number = std::fs::read_to_string(folder.join("SERIAL")).expect("the set has a number");
        serial = Some(number.trim().parse().unwrap());
        for path in inside(&folder, "wasm") {
            let mut packed = ZlibEncoder::new(Vec::new(), Compression::best());
            packed.write_all(&std::fs::read(&path).unwrap()).unwrap();
            let to = out.join(stem(&path)).with_extension("wasm.z");
            std::fs::write(&to, packed.finish().unwrap()).unwrap();
            writeln!(code, "    ({:?}, include_bytes!({to:?})),", stem(&path)).unwrap();
        }
    }
    writeln!(code, "];\npub const SERIAL: Option<u64> = {serial:?};").unwrap();
    std::fs::write(out.join("modules.rs"), code).unwrap();
}

/// The files of one kind in a folder, by name.
fn inside(folder: &Path, kind: &str) -> Vec<PathBuf> {
    let there = std::fs::read_dir(folder);
    let there = there.unwrap_or_else(|why| panic!("{}: {why}", folder.display()));
    let mut files: Vec<PathBuf> = there.map(|entry| entry.unwrap().path()).collect();
    files.retain(|path| path.extension().is_some_and(|end| end == kind));
    files.sort_by_key(|path| stem(path).to_owned());
    files
}

fn stem(path: &Path) -> &str {
    path.file_stem().unwrap().to_str().unwrap()
}

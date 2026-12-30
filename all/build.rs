// SPDX-License-Identifier: Apache-2.0

//! Lists the manifests: `programs/<id>.toml` for a program that needs no code, and
//! `<id>/<id>.toml` beside the code of the others.

use std::fmt::Write;
use std::path::{Path, PathBuf};

fn main() {
    let plugins = Path::new("..").canonicalize().unwrap();
    let programs = plugins.join("programs");
    println!("cargo::rerun-if-changed={}", programs.display());
    let mut files: Vec<PathBuf> = inside(&programs);
    for folder in inside(&plugins) {
        let id = folder.file_name().unwrap().to_owned();
        if folder.join("Cargo.toml").is_file() {
            let own = folder.join(id).with_extension("toml");
            println!("cargo::rerun-if-changed={}", own.display());
            files.push(own);
        }
    }
    files.retain(|path| path.extension().is_some_and(|end| end == "toml") && path.is_file());
    files.sort_by_key(|path| path.file_stem().unwrap().to_owned());
    let mut code = String::from("pub const MANIFESTS: &[(&str, &str)] = &[\n");
    for path in files {
        let id = path.file_stem().unwrap().to_str().unwrap();
        writeln!(code, "    ({id:?}, include_str!({:?})),", path.to_str().unwrap()).unwrap();
    }
    let serial = std::fs::read_to_string(programs.join("SERIAL")).unwrap();
    let serial: u64 = serial.trim().parse().unwrap();
    writeln!(code, "];\npub const SERIAL: u64 = {serial};").unwrap();
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("manifests.rs"), code).unwrap();
}

fn inside(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect()
}

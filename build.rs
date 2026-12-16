//! 把 `src/commands/`（内置命令库）整个嵌进 exe。
//!
//! 扫描 `src/commands/<action>/command.json` 及其下所有资源文件（脚本、音频等，支持二进制），
//! 生成 `$OUT_DIR/builtin_commands.rs`，由 `src/tools.rs` include 进来。
//! 这样部署时只拷一个 exe 就够了，终端不需要带 commands 目录。

use std::fs;
use std::path::{Path, PathBuf};

fn collect_files(dir: &Path, base: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_files(&p, base, out);
        } else {
            let rel = p
                .strip_prefix(base)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if rel == "command.json" || rel == "README.md" {
                continue;
            }
            out.push((rel, p));
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src/commands");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands");
    let mut items: Vec<String> = Vec::new();

    if let Ok(rd) = fs::read_dir(&root) {
        let mut dirs: Vec<PathBuf> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for d in dirs {
            let manifest_path = d.join("command.json");
            if !manifest_path.exists() {
                continue;
            }
            println!("cargo:rerun-if-changed={}", manifest_path.display());
            let action = d
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let manifest = fs::read_to_string(&manifest_path).unwrap_or_default();
            let mut files: Vec<(String, PathBuf)> = Vec::new();
            collect_files(&d, &d, &mut files);
            for (rel, p) in &files {
                println!("cargo:rerun-if-changed={}", p.display());
                println!("cargo:rerun-if-changed={}", rel);
            }
            let files_rs: Vec<String> = files
                .iter()
                .map(|(rel, p)| {
                    let abs = p.to_string_lossy().replace('\\', "/");
                    format!("({:?}, include_bytes!({:?}))", rel, abs)
                })
                .collect();
            items.push(format!(
                "    Builtin {{ action: {:?}, manifest: {:?}, files: &[{}] }},",
                action,
                manifest,
                files_rs.join(", ")
            ));
        }
    }

    let src = format!(
        "#[derive(Debug)]\npub struct Builtin {{ pub action: &'static str, pub manifest: &'static str, pub files: &'static [(&'static str, &'static [u8])] }}\npub static BUILTINS: &[Builtin] = &[\n{}\n];\n",
        items.join("\n")
    );
    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR 没设置");
    fs::write(Path::new(&out_dir).join("builtin_commands.rs"), src).expect("写 builtin_commands.rs 失败");
}

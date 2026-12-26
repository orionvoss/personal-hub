use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn collect_assets(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|e| panic!("failed to read {}: {e}", dir.display()));
    for entry in entries {
        let entry =
            entry.unwrap_or_else(|e| panic!("failed to read dir entry in {}: {e}", dir.display()));
        let path = entry.path();
        if path.is_dir() {
            collect_assets(root, &path, out);
        } else if path.is_file() {
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("");
            if !matches!(ext, "js" | "css" | "svg") {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .expect("asset inside dist root")
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            out.push((format!("/{rel}"), path));
        }
    }
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let dist_dir = manifest_dir.join("frontend").join("dist");
    let index_path = dist_dir.join("index.html");
    let assets_dir = dist_dir.join("assets").join("app");

    println!("cargo:rerun-if-changed=frontend/dist");
    println!("cargo:rerun-if-changed=frontend/dist/index.html");
    println!("cargo:rerun-if-changed=frontend/dist/assets/app");

    if !index_path.is_file() {
        panic!(
            "missing frontend build output at {}. Run ./scripts/build-frontend.sh before compiling Rust.",
            index_path.display()
        );
    }
    if !assets_dir.is_dir() {
        panic!(
            "missing frontend asset directory at {}. Run ./scripts/build-frontend.sh before compiling Rust.",
            assets_dir.display()
        );
    }

    let mut assets = Vec::new();
    collect_assets(&dist_dir, &assets_dir, &mut assets);
    assets.sort_by(|a, b| a.0.cmp(&b.0));
    if assets.is_empty() {
        panic!(
            "no JS/CSS assets found in {}. Run ./scripts/build-frontend.sh before compiling Rust.",
            assets_dir.display()
        );
    }

    let mut generated = String::new();
    generated.push_str(&format!(
        "pub(crate) const FRONTEND_INDEX_HTML: &str = include_str!({:?});\n",
        index_path.display().to_string()
    ));
    generated.push_str("pub(crate) const FRONTEND_ASSETS: &[StaticAsset] = &[\n");
    for (url, path) in &assets {
        let rel = path
            .strip_prefix(&manifest_dir)
            .expect("dist path inside manifest dir");
        println!("cargo:rerun-if-changed={}", rel.display());
        generated.push_str(&format!(
            "    ({:?}, include_str!({:?})),\n",
            url,
            path.display().to_string()
        ));
    }
    generated.push_str("];\n");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("frontend_assets.rs"), generated)
        .expect("write generated frontend_assets.rs");
}

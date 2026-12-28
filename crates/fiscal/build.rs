//! Puts every package of `packages/` in the binary, once it is known to be
//! well formed. They travel as JSON: a TOML reader would weigh on the browser.

use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

#[path = "src/package.rs"]
mod package;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=packages");
    let mut packages = Vec::new();
    for country in entries(Path::new("packages"))? {
        for path in entries(&country)? {
            let read = read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            packages.push(read);
        }
    }
    // The disk gives them in any order.
    packages.sort_by(|a, b| a.id.cmp(&b.id));
    let embedded = Path::new(&env::var("OUT_DIR")?).join("packages.json");
    fs::write(embedded, serde_json::to_string(&packages)?)?;
    Ok(())
}

/// What a folder holds, but for what the desktop hides in it.
fn entries(folder: &Path) -> Result<Vec<PathBuf>, Box<dyn Error>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        let entry = entry?;
        if !entry.file_name().as_encoded_bytes().starts_with(b".") {
            paths.push(entry.path());
        }
    }
    Ok(paths)
}

fn read(path: &Path) -> Result<package::Package, Box<dyn Error>> {
    let package: package::Package = toml::from_str(&fs::read_to_string(path)?)?;
    package.check()?;
    // One place for each id, so no copy left behind can stand in for it.
    let place = format!("packages/{}.toml", package.id.replacen('-', "/", 1));
    if path != Path::new(&place) {
        return Err(format!("{} belongs in {place}", package.id).into());
    }
    Ok(package)
}

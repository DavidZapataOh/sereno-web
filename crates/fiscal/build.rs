//! Puts every package of `packages/` in the binary, once it is known to be
//! well formed. They travel as JSON: a TOML reader would weigh on the browser.

use std::{env, error::Error, fs, path::Path};

#[path = "src/package.rs"]
mod package;

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed=packages");
    let mut packages = Vec::new();
    for country in fs::read_dir("packages")? {
        for file in fs::read_dir(country?.path())? {
            let path = file?.path();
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

fn read(path: &Path) -> Result<package::Package, Box<dyn Error>> {
    let package: package::Package = toml::from_str(&fs::read_to_string(path)?)?;
    package.check()?;
    let named = path.with_extension("");
    let named: Vec<_> = named
        .iter()
        .rev()
        .take(2)
        .filter_map(|p| p.to_str())
        .collect();
    if package.id != format!("{}-{}", named[1], named[0]) {
        return Err(format!("its id is {}", package.id).into());
    }
    Ok(package)
}

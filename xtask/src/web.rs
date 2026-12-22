//! `cargo xtask web`: builds the station page in `web/`, which `mw-web` embeds from
//! `web/build/`. The management UI's [`crate::ui::build`], for the public page.
//!
//! **D-58** applies unchanged: the page is architecture-independent, so it is built once,
//! natively, before the cross matrix, and `cargo xtask dist` refuses a missing or stale one
//! ([`stale`]).

use std::path::{Path, PathBuf};

/// Install, check, lint, test and build the page.
pub fn build(root: &Path) -> Result<(), String> {
    let web = root.join("web");
    if !web.join("package.json").is_file() {
        return Err(format!(
            "there is no station page project at {}",
            web.display()
        ));
    }
    for args in [
        &["install", "--frozen-lockfile"][..],
        &["run", "check"],
        &["run", "lint"],
        &["run", "test"],
        &["run", "build"],
    ] {
        run(&web, args)?;
    }
    println!("web: built web/build");
    Ok(())
}

/// The first source newer than the built page, or `None` when the build is current.
///
/// A timestamp comparison, for [`crate::ui::stale`]'s reason. The data API's schema counts:
/// the page's client is generated from it, so a schema edit without a rebuild ships a page
/// speaking last release's contract.
pub fn stale(root: &Path) -> Result<Option<PathBuf>, String> {
    let web = root.join("web");
    let built = web.join("build/index.html");
    let built_at = std::fs::metadata(&built)
        .and_then(|m| m.modified())
        .map_err(|_| {
            format!(
                "there is no station page at {}",
                web.join("build").display()
            )
        })?;
    let mut sources = Vec::new();
    walk(&web.join("src"), &mut sources);
    walk(&web.join("public"), &mut sources);
    walk(&web.join("scripts"), &mut sources);
    for file in [
        "index.html",
        "package.json",
        "pnpm-lock.yaml",
        "svelte.config.js",
        "vite.config.ts",
        "tsconfig.json",
        "buf.gen.yaml",
    ] {
        sources.push(web.join(file));
    }
    // The two schemas `scripts/gen.mjs` generates the client from.
    sources.push(root.join("crates/mw-proto/proto/data_v2.proto"));
    sources.push(root.join("generated/proto/data_v2_values.proto"));
    for source in sources {
        // Generated code is rebuilt from the schema, which is in the list itself.
        if source.starts_with(web.join("src/gen")) {
            continue;
        }
        let Ok(modified) = std::fs::metadata(&source).and_then(|m| m.modified()) else {
            continue;
        };
        if modified > built_at {
            return Ok(Some(source));
        }
    }
    Ok(None)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn run(dir: &Path, args: &[&str]) -> Result<(), String> {
    let status = std::process::Command::new("pnpm")
        .args(args)
        .current_dir(dir)
        .status()
        .map_err(|e| {
            format!(
                "running `pnpm {}`: {e}. The station page needs pnpm and Node on PATH; the \
                 Rust build does not, which is why the page is built by its own command.",
                args.join(" ")
            )
        })?;
    if !status.success() {
        return Err(format!("`pnpm {}` failed with {status}", args.join(" ")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_build_is_an_error_and_not_current() {
        let dir = std::env::temp_dir().join(format!("mw-web-stale-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("web/src")).expect("a scratch tree");
        assert!(stale(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each schema the client is generated from makes the page stale, not just the service's.
    #[test]
    fn a_newer_schema_makes_the_page_stale() {
        let dir = std::env::temp_dir().join(format!("mw-web-schema-{}", std::process::id()));
        let built = dir.join("web/build/index.html");
        std::fs::create_dir_all(built.parent().expect("a parent")).expect("a scratch tree");
        let older = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        for schema in [
            "crates/mw-proto/proto/data_v2.proto",
            "generated/proto/data_v2_values.proto",
        ] {
            let _ = std::fs::remove_dir_all(dir.join("crates"));
            let _ = std::fs::remove_dir_all(dir.join("generated"));
            std::fs::write(&built, "").expect("a page");
            std::fs::File::options()
                .write(true)
                .open(&built)
                .and_then(|f| f.set_modified(older))
                .expect("an older page");
            let path = dir.join(schema);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("a schema folder");
            std::fs::write(&path, "").expect("a schema");
            assert_eq!(stale(&dir), Ok(Some(path)), "{schema}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! Build and package one release artefact.
//!
//! The release workflow's matrix comes from `ci/release.toml`, and so does this command,
//! so the set of targets is stated once. Everything here is local-runnable: `cargo xtask
//! dist --target aarch64-unknown-linux-musl` produces exactly the artefact CI would.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct Config {
    release: Release,
    #[serde(rename = "target")]
    targets: Vec<Target>,
}

#[derive(Debug, Deserialize)]
struct Release {
    binary: String,
    package: String,
    crate_manifest: String,
    profile: String,
}

#[derive(Debug, Deserialize)]
struct Target {
    triple: String,
    label: String,
    #[serde(default)]
    docker_platform: String,
    #[serde(default)]
    deb_arch: String,
    #[serde(default)]
    rpm_arch: String,
}

fn load_config() -> Result<Config, String> {
    let path = crate::repo_root().join("ci/release.toml");
    let text =
        std::fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    toml::from_str(&text).map_err(|e| format!("parsing {}: {e}", path.display()))
}

/// Emits the release matrix as JSON for a GitHub Actions `strategy.matrix`, so the
/// workflow does not restate the target list and cannot drift from it.
///
/// `--linux-only` drops targets that produce no container image or package, which is how
/// the container job gets its platform list.
///
/// `--profile` prints `[release].profile` on its own instead, because `cargo deb` and
/// `cargo generate-rpm` need it and a workflow that hardcoded `dist` would be a second
/// place for the profile to be written. It was the first place it went wrong: the packaging
/// step looked in `target/<triple>/release/` for a binary this file had built into
/// `target/<triple>/dist/`, and the release failed after the cross-compile had succeeded.
pub fn targets(args: &[String]) -> Result<(), String> {
    let cfg = load_config()?;
    if args.iter().any(|a| a == "--profile") {
        println!("{}", cfg.release.profile);
        return Ok(());
    }
    let linux_only = args.iter().any(|a| a == "--linux-only");
    let entries: Vec<String> = cfg
        .targets
        .iter()
        .filter(|t| !linux_only || !t.docker_platform.is_empty())
        .map(|t| {
            format!(
                r#"{{"triple":"{}","label":"{}","docker_platform":"{}","deb_arch":"{}","rpm_arch":"{}"}}"#,
                t.triple, t.label, t.docker_platform, t.deb_arch, t.rpm_arch
            )
        })
        .collect();
    println!("{{\"include\":[{}]}}", entries.join(","));
    Ok(())
}

pub fn main(args: &[String]) -> Result<(), String> {
    let triple = crate::flag_value(args, "--target")
        .ok_or_else(|| "usage: cargo xtask dist --target <triple> [--version <v>]".to_string())?;
    let version = crate::flag_value(args, "--version").unwrap_or_else(|| "0.0.0-dev".to_string());
    let out_dir = crate::flag_value(args, "--out").unwrap_or_else(|| "dist".to_string());

    let root = crate::repo_root();
    let cfg = load_config()?;

    let target = cfg
        .targets
        .iter()
        .find(|t| t.triple == triple)
        .ok_or_else(|| {
            format!(
                "{triple} is not in ci/release.toml. Known targets: {}",
                cfg.targets
                    .iter()
                    .map(|t| t.triple.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;

    if !root.join(&cfg.release.crate_manifest).exists() {
        return Err(format!(
            "{} does not exist, so there is no daemon to release yet.\n  \
             The crate layout under crates/ is W3 §1's decision (DESIGN.md R-4). The \
             cross-compilation toolchains this pipeline needs are verified independently \
             of it — see ci/spike/armv6-cross-spike.sh and docs/release.md Appendix A.",
            cfg.release.crate_manifest
        ));
    }

    // **D-58**: the management UI's bundle is built **once, natively, before** the cross
    // matrix, and this command fails if it is missing or stale.
    //
    // It is deliberately not built here. `dist` runs once per target, so building the
    // bundle inside it would build architecture-independent static files N times -- and it
    // would put a Node toolchain in every `cross` container, which is the thing D-58 calls
    // "strictly harder". `cargo xtask ui` is the one place that builds it, the release
    // workflow runs that once and carries the result into the matrix, and what is enforced
    // here is the invariant: a release artefact can never contain a stale bundle.
    match crate::ui::stale(&root) {
        Ok(None) => println!("ui: the committed bundle is current"),
        Ok(Some(source)) => {
            return Err(format!(
                "the UI bundle is stale: {} is newer than ui/build/index.html.\n  \
                 A release artefact containing a stale bundle is the defect D-58 exists to \
                 prevent, so this fails rather than packaging it. Run `cargo xtask ui`.",
                source.display()
            ))
        }
        Err(e) => {
            return Err(format!(
                "{e}.\n  `cargo xtask dist` embeds the management UI, so the bundle has to \
                 exist first. Run `cargo xtask ui` -- once, natively, before the matrix \
                 (D-58)."
            ))
        }
    }

    // The station page, under the same rule: `cargo xtask web` builds it once, natively.
    match crate::web::stale(&root) {
        Ok(None) => println!("web: the station page is current"),
        Ok(Some(source)) => {
            return Err(format!(
                "the station page is stale: {} is newer than web/build/index.html.\n  \
                 Run `cargo xtask web` (D-58).",
                source.display()
            ))
        }
        Err(e) => {
            return Err(format!(
                "{e}.\n  `cargo xtask dist` embeds the station page, so it has to exist \
                 first. Run `cargo xtask web` -- once, natively, before the matrix (D-58)."
            ))
        }
    }

    let builder = builder_for(&triple);
    println!(
        "building {} for {triple} with {}",
        cfg.release.package, builder
    );
    let status = Command::new(&builder)
        .current_dir(&root)
        .args([
            "build",
            "--locked",
            "--profile",
            &cfg.release.profile,
            "--package",
            &cfg.release.package,
            "--target",
            &triple,
        ])
        .env("MW_VERSION", &version)
        // `cross` builds in a container, which sees only the variables named here.
        .env("CROSS_BUILD_ENV_PASSTHROUGH", "MW_VERSION")
        .status()
        .map_err(|e| format!("running {builder}: {e}"))?;
    if !status.success() {
        return Err(format!("{builder} build exited with {status}"));
    }

    // Every release target is Linux. Windows amd64 was dropped by owner decision
    // (docs/release.md Decision 32), which is what removes the `.exe`/zip branch
    // that used to live here.
    let bin_name = cfg.release.binary.clone();
    let built = root
        .join("target")
        .join(&triple)
        .join(&cfg.release.profile)
        .join(&bin_name);
    if !built.exists() {
        return Err(format!(
            "expected {} to exist after the build",
            built.display()
        ));
    }

    let out = root.join(&out_dir);
    std::fs::create_dir_all(&out).map_err(|e| format!("creating {}: {e}", out.display()))?;
    let stem = format!("{}_{}_{}", cfg.release.binary, version, target.label);
    let archive = pack_tar(&out, &stem, &built, &bin_name)?;
    let digest = sha256(&archive)?;
    std::fs::write(
        archive.with_extension(format!(
            "{}.sha256",
            archive.extension().unwrap_or_default().to_string_lossy()
        )),
        format!("{digest}  {}\n", file_name(&archive)),
    )
    .map_err(|e| format!("writing the checksum: {e}"))?;

    println!("{}  {digest}", archive.display());
    Ok(())
}

/// `cross` is used for every target that is not the host, because it carries the ARMv6 and
/// musl toolchains. Overriding it with CARGO is what lets a developer build the host target
/// without Docker.
fn builder_for(triple: &str) -> String {
    if let Ok(explicit) = std::env::var("MW_BUILDER") {
        return explicit;
    }
    let host = std::env::var("MW_HOST_TRIPLE").unwrap_or_default();
    if !host.is_empty() && host == triple {
        return std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    }
    "cross".to_string()
}

/// The v2 API's schema, shipped so an app can generate its types from the server it talks
/// to. Both are required: an archive without them is a release apps cannot build against.
const PROTOS: [&str; 2] = [
    "crates/mw-proto/proto/data_v2.proto",
    "generated/proto/data_v2_values.proto",
];

fn pack_tar(out: &Path, stem: &str, built: &Path, bin_name: &str) -> Result<PathBuf, String> {
    let staging = out.join(stem);
    stage(&staging, built, bin_name)?;
    let archive = out.join(format!("{stem}.tar.gz"));
    // --sort, --mtime and the ownership flags make the archive byte-identical for the same
    // input, which is what lets a rebuilt tag be compared against a published one.
    let status = Command::new("tar")
        .current_dir(out)
        .args([
            "--sort=name",
            "--mtime=@0",
            "--owner=0",
            "--group=0",
            "--numeric-owner",
            "-czf",
        ])
        .arg(&archive)
        .arg(stem)
        .status()
        .map_err(|e| format!("running tar: {e}"))?;
    if !status.success() {
        return Err(format!("tar exited with {status}"));
    }
    let _ = std::fs::remove_dir_all(&staging);
    Ok(archive)
}

/// The archive's tree: the binary, the documents, and `proto/`.
fn stage(staging: &Path, built: &Path, bin_name: &str) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(staging);
    std::fs::create_dir_all(staging).map_err(|e| format!("staging: {e}"))?;
    std::fs::copy(built, staging.join(bin_name)).map_err(|e| format!("copying the binary: {e}"))?;
    for extra in ["README.md", "LICENSE", "docs/release.md"] {
        let src = crate::repo_root().join(extra);
        if src.exists() {
            let dst = staging.join(file_name(&src));
            std::fs::copy(&src, &dst).map_err(|e| format!("copying {extra}: {e}"))?;
        }
    }
    let protos = staging.join("proto");
    std::fs::create_dir_all(&protos).map_err(|e| format!("staging proto/: {e}"))?;
    for proto in PROTOS {
        let src = crate::repo_root().join(proto);
        std::fs::copy(&src, protos.join(file_name(&src)))
            .map_err(|e| format!("copying {proto}: {e}"))?;
    }
    Ok(())
}

fn sha256(path: &Path) -> Result<String, String> {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .map_err(|e| format!("running sha256sum: {e}"))?;
    if !out.status.success() {
        return Err(format!("sha256sum exited with {}", out.status));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace()
        .next()
        .map(str::to_string)
        .ok_or_else(|| "sha256sum produced no digest".to_string())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_staged_archive_carries_the_v2_proto_files() {
        let root = std::env::temp_dir().join(format!("mw-dist-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("a scratch directory");
        let built = root.join("built");
        std::fs::write(&built, b"binary").expect("a stand-in binary");
        let staging = root.join("modernweather-test");

        stage(&staging, &built, "modernweather").expect("stages");

        assert!(staging.join("modernweather").is_file());
        for name in ["data_v2.proto", "data_v2_values.proto"] {
            let staged = std::fs::read(staging.join("proto").join(name)).expect(name);
            assert!(!staged.is_empty(), "{name}");
        }
        let service =
            std::fs::read_to_string(staging.join("proto/data_v2.proto")).expect("the service");
        assert!(service.contains("service WeatherData"));
        let _ = std::fs::remove_dir_all(&root);
    }
}

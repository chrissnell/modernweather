// `cargo xtask data-schema [--check]` — the `data-schema-drift` gate's command.
//
//   crates/mw-api-data ──▶ utoipa ──▶ generated/openapi/data.json
//
// The v2 data API's OpenAPI document, for anyone writing a client against /data/v2. Its own
// gate for `mgmt-schema-drift`'s reason (D-57): its input is a crate's types, not the
// registry, so `codegen --check` keeps meaning only "generated/ matches the registry".
// No TypeScript: the website's scripts that read v2 are plain JavaScript.

use std::path::Path;
use std::process::ExitCode;

/// The file this emitter owns, so `codegen` does not prune it as an orphan.
pub const OWNED: &[&str] = &["generated/openapi/data.json"];

pub fn main(root: &Path, check: bool) -> Result<ExitCode, String> {
    let json = mw_api_data::openapi::openapi_json()
        .map_err(|e| format!("the data API document could not be serialised: {e}"))?;
    let path = root.join(OWNED[0]);

    if !check {
        std::fs::write(&path, &json).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("data-schema: wrote {}", OWNED[0]);
        return Ok(ExitCode::SUCCESS);
    }

    match std::fs::read_to_string(&path) {
        Ok(have) if have == json => {
            println!(
                "data-schema --check: {} matches crates/mw-api-data",
                OWNED[0]
            );
            Ok(ExitCode::SUCCESS)
        }
        Ok(have) => {
            eprintln!(
                "data-schema --check: {} does not match crates/mw-api-data{}",
                OWNED[0],
                crate::mgmt::first_difference(&have, &json)
            );
            eprintln!("\nRun `cargo xtask data-schema` and commit the result.");
            Ok(ExitCode::from(1))
        }
        Err(_) => {
            eprintln!("data-schema --check: {} is missing", OWNED[0]);
            eprintln!("\nRun `cargo xtask data-schema` and commit the result.");
            Ok(ExitCode::from(1))
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_document_says_it_is_generated() {
        let json = mw_api_data::openapi::openapi_json().expect("serialises");
        assert!(json.contains("DO NOT EDIT"));
        assert!(json.contains("cargo xtask data-schema"));
    }
}

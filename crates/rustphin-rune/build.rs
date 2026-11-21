//! Turns the bundled Lucide icons (`crates/rustphin/icons/*.svg`) into RUNE
//! icons: each file's elements, drawn in their element's colour, in a 24-unit
//! square (`icons.rs` in `OUT_DIR`, one `static` per file, upper-snake-case).

use std::{env, fmt::Write as _, fs, path::Path};

fn main() {
    let dir = Path::new("../rustphin/icons");
    println!("cargo::rerun-if-changed={}", dir.display());
    let mut names: Vec<_> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "svg"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut out = String::new();
    let mut lookup = String::from(
        "/// The bundled icon named `name` (Lucide's own name), if bundled.\npub fn by_name(name: &str) -> Option<&'static rune::Icon> {\n    Some(match name {\n",
    );
    for path in names {
        let (Some(stem), Ok(svg)) = (
            path.file_stem().and_then(|s| s.to_str()),
            fs::read_to_string(&path),
        ) else {
            continue;
        };
        let Some(open) = svg
            .find("<svg")
            .and_then(|at| svg[at..].find('>').map(|end| at + end + 1))
        else {
            continue;
        };
        let Some(close) = svg.rfind("</svg>") else {
            continue;
        };
        let body = svg[open..close].trim();
        let ident: String = stem.to_uppercase().replace('-', "_");
        let ident = if ident.starts_with(|c: char| c.is_ascii_digit()) {
            format!("I{ident}")
        } else {
            ident
        };
        let _ = writeln!(lookup, "        {stem:?} => &{ident},");
        let _ = writeln!(
            out,
            "/// Lucide's `{stem}`.\npub static {ident}: rune::Icon = rune::Icon {{ name: {stem:?}, view: 24.0, body: {:?} }};",
            format!(
                "<g fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\">{body}</g>"
            )
        );
    }
    lookup.push_str("        _ => return None,\n    })\n}\n");
    out.push_str(&lookup);
    let target = Path::new(&env::var("OUT_DIR").unwrap_or_default()).join("icons.rs");
    if let Err(error) = fs::write(&target, out) {
        panic!("cannot write {}: {error}", target.display());
    }
}

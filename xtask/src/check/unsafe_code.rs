//! Unsafe code is allowed only in the crates that `PLAN.md` section 5 names. The compiler lint
//! can be switched off with one attribute, so this check reads the source itself.

use crate::util::{self, Failure, Result};
use proc_macro2::{TokenStream, TokenTree};
use std::path::Path;

/// Crates that may use unsafe code. Add to this list and to `PLAN.md` section 5 together.
pub const ALLOWED: [&str; 7] = [
    "valkyrie-asset",
    "valkyrie-ecs",
    "valkyrie-engine",
    "valkyrie-gpu",
    "valkyrie-physics",
    "valkyrie-save",
    "valkyrie-script",
];

/// The crate that may write `#[unsafe(no_mangle)]` and no other unsafe code: a Wasm module's
/// exports cannot be named without it, and this crate makes them for every game.
const NAMES_EXPORTS: &str = "valkyrie-game";

/// Lines of `source` that use unsafe code or switch the lint for it off, not counting
/// `unsafe(no_mangle)` when `exports` is true. `None` when the source cannot be read as Rust.
fn findings(source: &str, exports: bool) -> Option<Vec<usize>> {
    fn walk(tokens: TokenStream, exports: bool, lines: &mut Vec<usize>) {
        let mut tokens = tokens.into_iter().peekable();
        while let Some(token) = tokens.next() {
            match token {
                // `forbid(..)` and `deny(..)` only make the rule stricter: leave their list out.
                TokenTree::Ident(word) if word == "forbid" || word == "deny" => {
                    tokens.next_if(|next| matches!(next, TokenTree::Group(_)));
                }
                TokenTree::Ident(word) if word == "unsafe" || word == "unsafe_code" => {
                    let names_export = exports
                        && matches!(tokens.peek(), Some(TokenTree::Group(g)) if g.stream().to_string() == "no_mangle");
                    if !names_export {
                        lines.push(word.span().start().line);
                    }
                }
                TokenTree::Group(group) => walk(group.stream(), exports, lines),
                _ => {}
            }
        }
    }
    let tokens: TokenStream = source.parse().ok()?;
    let mut lines = Vec::new();
    walk(tokens, exports, &mut lines);
    lines.dedup();
    Some(lines)
}

pub fn check(root: &Path) -> Result {
    let mut wrong = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if ALLOWED.contains(&name.as_str()) {
            continue;
        }
        let rust = |p: &Path| p.extension().is_some_and(|e| e == "rs");
        for file in util::files_below(&entry.path(), &|folder| folder == "target", &rust) {
            let source = util::read(&file)?;
            let at = util::relative(&file, root);
            match findings(&source, name == NAMES_EXPORTS) {
                Some(lines) => wrong.extend(lines.iter().map(|line| format!("{at}:{line}"))),
                None => wrong.push(format!("{at}: not valid Rust, so it cannot be checked")),
            }
        }
    }
    if wrong.is_empty() {
        return Ok(());
    }
    wrong.sort();
    Err(Failure::new(
        format!("unsafe code outside the allowed crates:\n  {}", wrong.join("\n  ")),
        "write it safely, or add the crate to PLAN.md section 5 and to xtask/src/check/unsafe_code.rs, and say why",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_unsafe_code_and_ignores_words_about_it() {
        let clean = "//! unsafe words\n#![forbid(unsafe_code)]\n/* unsafe */ fn f() { let _ = \"unsafe { }\"; }";
        assert_eq!(findings(clean, false), Some(vec![]));
        assert_eq!(findings("fn f() {\n    unsafe { g() }\n}", false), Some(vec![2]));
        assert_eq!(findings("#![allow(unsafe_code)]", false), Some(vec![1]));
        assert_eq!(findings("#![deny(unsafe_code)]\nunsafe fn f() {}", false), Some(vec![2]));
        assert_eq!(findings("#![deny(missing_docs)]\nunsafe fn f() {}", false), Some(vec![2]));
    }

    #[test]
    fn fails_for_a_crate_that_is_not_on_the_list() {
        let root = util::tests::folder("unsafe");
        util::write(&root.join("crates/valkyrie-scene/src/lib.rs"), "fn f() { unsafe {} }").unwrap();
        util::write(&root.join("crates/valkyrie-ecs/src/lib.rs"), "fn f() { unsafe {} }").unwrap();
        let message = check(&root).unwrap_err().what;
        assert!(message.contains("crates/valkyrie-scene/src/lib.rs:1"), "{message}");
        assert!(!message.contains("valkyrie-ecs"), "{message}");
    }

    #[test]
    fn the_game_crate_may_name_its_wasm_exports_and_nothing_else() {
        let root = util::tests::folder("unsafe-exports");
        let exports = "#[unsafe(no_mangle)]\nextern \"C\" fn vk_run() {}\n";
        util::write(&root.join("crates/valkyrie-game/src/lib.rs"), exports).unwrap();
        assert!(check(&root).is_ok());

        util::write(&root.join("crates/valkyrie-game/src/lib.rs"), &format!("{exports}fn f() {{ unsafe {{}} }}"))
            .unwrap();
        let message = check(&root).unwrap_err().what;
        assert!(message.contains("crates/valkyrie-game/src/lib.rs:3"), "{message}");
        assert!(!message.contains("lib.rs:1"), "{message}");

        // Elsewhere the attribute is unsafe code like any other.
        util::write(&root.join("crates/valkyrie-game/src/lib.rs"), "").unwrap();
        util::write(&root.join("crates/valkyrie-scene/src/lib.rs"), exports).unwrap();
        assert!(check(&root).is_err());
    }
}

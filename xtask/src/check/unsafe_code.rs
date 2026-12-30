//! Unsafe code is allowed only in the crates that `PLAN.md` section 5 names. The compiler lint
//! can be switched off with one attribute, so this check reads the source itself.

use crate::util::{self, Failure, Result};
use proc_macro2::{TokenStream, TokenTree};
use std::path::Path;

/// Crates that may use unsafe code. Add to this list and to `PLAN.md` section 5 together.
pub const ALLOWED: [&str; 8] = [
    "valkyrie-asset",
    "valkyrie-ecs",
    // Writes the `unsafe impl` lines for component types, on behalf of `valkyrie-ecs`.
    "valkyrie-ecs-derive",
    "valkyrie-engine",
    "valkyrie-gpu",
    "valkyrie-physics",
    "valkyrie-save",
    "valkyrie-script",
];

/// Lines of `source` that use unsafe code or switch the lint for it off. `None` when the
/// source cannot be read as Rust.
fn findings(source: &str) -> Option<Vec<usize>> {
    fn walk(tokens: TokenStream, lines: &mut Vec<usize>) {
        let mut tokens = tokens.into_iter().peekable();
        while let Some(token) = tokens.next() {
            match token {
                // `forbid(..)` and `deny(..)` only make the rule stricter: leave their list out.
                TokenTree::Ident(word) if word == "forbid" || word == "deny" => {
                    tokens.next_if(|next| matches!(next, TokenTree::Group(_)));
                }
                TokenTree::Ident(word) if word == "unsafe" || word == "unsafe_code" => {
                    lines.push(word.span().start().line);
                }
                TokenTree::Group(group) => walk(group.stream(), lines),
                _ => {}
            }
        }
    }
    let tokens: TokenStream = source.parse().ok()?;
    let mut lines = Vec::new();
    walk(tokens, &mut lines);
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
            match findings(&source) {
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
        assert_eq!(findings(clean), Some(vec![]));
        assert_eq!(findings("fn f() {\n    unsafe { g() }\n}"), Some(vec![2]));
        assert_eq!(findings("#![allow(unsafe_code)]"), Some(vec![1]));
        assert_eq!(findings("#![deny(unsafe_code)]\nunsafe fn f() {}"), Some(vec![2]));
        assert_eq!(findings("#![deny(missing_docs)]\nunsafe fn f() {}"), Some(vec![2]));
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
}

//! The public interface of each crate, written out from its source into `interface.txt`. A
//! change to it fails the check until the new list is accepted in the same change.
//!
//! Every item declared `pub` is listed, under the module it is in. That is a little more than
//! a caller can reach (a `pub` item in a private module), never less.

use crate::util::{self, Failure, Result};
use quote::ToTokens;
use std::path::{Path, PathBuf};
use syn::{Attribute, Fields, ImplItem, Item, TraitItem, Visibility};

/// Tokens as compact, readable text.
fn text(tokens: impl ToTokens) -> String {
    let mut out = tokens.to_token_stream().to_string();
    for (from, to) in [
        (" :: ", "::"),
        (":: ", "::"),
        (" < ", "<"),
        ("< ", "<"),
        (" >", ">"),
        (" (", "("),
        ("( ", "("),
        (" )", ")"),
        (" ,", ","),
        (" : ", ": "),
        (" ;", ";"),
        ("& ", "&"),
        ("# [", "#["),
        ("[ ", "["),
        (" ]", "]"),
        ("' ", "'"),
    ] {
        out = out.replace(from, to);
    }
    out
}

fn public(vis: &Visibility) -> bool {
    matches!(vis, Visibility::Public(_))
}

fn test_only(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|a| a.path().is_ident("cfg") && text(&a.meta).contains("test"))
}

fn has(attributes: &[Attribute], name: &str) -> bool {
    attributes.iter().any(|a| a.path().is_ident(name))
}

/// The traits a type derives, which are part of what a caller can do with it.
fn derives(attributes: &[Attribute]) -> String {
    let lists: Vec<String> = attributes
        .iter()
        .filter(|a| a.path().is_ident("derive"))
        .filter_map(|a| a.meta.require_list().ok().map(|list| text(&list.tokens)))
        .collect();
    if lists.is_empty() { String::new() } else { format!(" derives({})", lists.join(", ")) }
}

fn fields(fields: &Fields, only_public: bool) -> String {
    let each = |f: &syn::Field| {
        let ty = text(&f.ty);
        match &f.ident {
            Some(name) => format!("{name}: {ty}"),
            None => ty,
        }
    };
    let shown: Vec<String> = fields.iter().filter(|f| !only_public || public(&f.vis)).map(each).collect();
    let hidden = if shown.len() < fields.len() { if shown.is_empty() { ".." } else { ", .." } } else { "" };
    match fields {
        Fields::Named(_) => format!(" {{ {}{hidden} }}", shown.join(", ")),
        Fields::Unnamed(_) => format!("({}{hidden})", shown.join(", ")),
        Fields::Unit => String::new(),
    }
}

/// Adds the interface lines of one list of items. `module` ends with `::` or is empty.
fn items(list: &[Item], module: &str, folder: &Path, lines: &mut Vec<String>) -> Result {
    for item in list {
        match item {
            Item::Mod(m) if !test_only(&m.attrs) => {
                let name = m.ident.to_string();
                if public(&m.vis) {
                    lines.push(format!("mod {module}{name}"));
                }
                let inner = format!("{module}{name}::");
                match &m.content {
                    Some((_, content)) => items(content, &inner, &folder.join(&name), lines)?,
                    None => file(&module_file(folder, &name)?, &inner, &folder.join(&name), lines)?,
                }
            }
            Item::Fn(f) if has(&f.attrs, "proc_macro_derive") || has(&f.attrs, "proc_macro_attribute") => {
                let attribute = f.attrs.iter().find(|a| !a.path().is_ident("doc")).map(text).unwrap_or_default();
                lines.push(format!("macro {module}{attribute}"));
            }
            Item::Fn(f) if public(&f.vis) && !test_only(&f.attrs) => {
                lines.push(format!("{module}{}", text(&f.sig)));
            }
            Item::Struct(s) if public(&s.vis) => {
                let (name, generics) = (&s.ident, text(&s.generics));
                let shape = fields(&s.fields, true);
                lines.push(format!("struct {module}{name}{generics}{shape}{}", derives(&s.attrs)));
            }
            Item::Enum(e) if public(&e.vis) => {
                let variants: Vec<String> =
                    e.variants.iter().map(|v| format!("{}{}", v.ident, fields(&v.fields, false))).collect();
                let (name, generics) = (&e.ident, text(&e.generics));
                let shape = variants.join(", ");
                lines.push(format!("enum {module}{name}{generics} {{ {shape} }}{}", derives(&e.attrs)));
            }
            Item::Trait(t) if public(&t.vis) => {
                let kind = if t.unsafety.is_some() { "unsafe trait" } else { "trait" };
                let name = format!("{module}{}", t.ident);
                let bounds =
                    if t.supertraits.is_empty() { String::new() } else { format!(": {}", text(&t.supertraits)) };
                lines.push(format!("{kind} {name}{}{bounds}", text(&t.generics)));
                for item in &t.items {
                    match item {
                        TraitItem::Fn(f) => lines.push(format!("trait {name}::{}", text(&f.sig))),
                        TraitItem::Const(c) => {
                            let value = c.default.as_ref().map(|(_, v)| format!(" = {}", text(v))).unwrap_or_default();
                            lines.push(format!("trait {name}::const {}: {}{value}", c.ident, text(&c.ty)));
                        }
                        TraitItem::Type(a) => lines.push(format!("trait {name}::type {}", a.ident)),
                        _ => {}
                    }
                }
            }
            Item::Type(a) if public(&a.vis) => {
                lines.push(format!("type {module}{}{} = {}", a.ident, text(&a.generics), text(&a.ty)));
            }
            Item::Const(c) if public(&c.vis) => {
                lines.push(format!("const {module}{}: {} = {}", c.ident, text(&c.ty), text(&c.expr)));
            }
            Item::Static(s) if public(&s.vis) => lines.push(format!("static {module}{}: {}", s.ident, text(&s.ty))),
            Item::Use(u) if public(&u.vis) => lines.push(format!("use {module}: {}", text(&u.tree))),
            Item::Macro(m) if has(&m.attrs, "macro_export") => {
                lines.push(format!("macro_rules {}", m.ident.as_ref().map(ToString::to_string).unwrap_or_default()));
            }
            // A macro call at item level can make `impl`s and items, so what it is given counts.
            Item::Macro(m) if m.ident.is_none() && !test_only(&m.attrs) => {
                lines.push(format!("call {module}{}!({})", text(&m.mac.path), text(&m.mac.tokens)));
            }
            Item::Impl(block) if !test_only(&block.attrs) => {
                let target = text(&block.self_ty);
                let generics = text(&block.generics);
                if let Some((_, path, _)) = &block.trait_ {
                    lines.push(format!("impl{generics} {} for {target}", text(path)));
                } else {
                    for item in &block.items {
                        match item {
                            ImplItem::Fn(f) if public(&f.vis) && !test_only(&f.attrs) => {
                                lines.push(format!("impl{generics} {target}: {}", text(&f.sig)));
                            }
                            ImplItem::Const(c) if public(&c.vis) => {
                                let (ty, value) = (text(&c.ty), text(&c.expr));
                                lines.push(format!("impl{generics} {target}: const {}: {ty} = {value}", c.ident));
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn module_file(folder: &Path, name: &str) -> Result<PathBuf> {
    let beside = folder.join(format!("{name}.rs"));
    if beside.is_file() {
        return Ok(beside);
    }
    let inside = folder.join(name).join("mod.rs");
    if inside.is_file() {
        return Ok(inside);
    }
    Err(Failure::new(format!("cannot find module {name} in {}", folder.display()), "check the `mod` line"))
}

fn file(path: &Path, module: &str, folder: &Path, lines: &mut Vec<String>) -> Result {
    let parsed = syn::parse_file(&util::read(path)?)
        .map_err(|e| Failure::new(format!("{}: {e}", path.display()), "fix the syntax error"))?;
    items(&parsed.items, module, folder, lines)
}

/// The interface list of the crate in `folder`, one item per line, sorted.
pub fn list(folder: &Path) -> Result<String> {
    let src = folder.join("src");
    let mut lines = Vec::new();
    file(&src.join("lib.rs"), "", &src, &mut lines)?;
    lines.sort();
    lines.dedup();
    let mut out = String::from("# Public interface, generated by `cargo xtask interface --accept`. Do not edit.\n");
    for line in lines {
        out.push_str(&line);
        out.push('\n');
    }
    Ok(out)
}

fn crates(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root.join("crates"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("src/lib.rs").is_file())
        .collect();
    found.sort();
    found
}

/// Writes every crate's list. The difference then shows in the change under review.
pub fn accept(root: &Path) -> Result {
    for folder in crates(root) {
        util::write(&folder.join("interface.txt"), &list(&folder)?)?;
    }
    Ok(())
}

pub fn check(root: &Path) -> Result {
    let mut report = Vec::new();
    for folder in crates(root) {
        let now = list(&folder)?;
        let accepted = std::fs::read_to_string(folder.join("interface.txt")).unwrap_or_default().replace('\r', "");
        if now == accepted {
            continue;
        }
        let name = util::relative(&folder, root);
        let gone = accepted.lines().filter(|l| !now.lines().any(|n| n == *l)).map(|l| format!("  - {l}"));
        let new = now.lines().filter(|l| !accepted.lines().any(|a| a == *l)).map(|l| format!("  + {l}"));
        let mut changes: Vec<String> = gone.chain(new).collect();
        if changes.len() > 30 {
            let more = changes.len() - 30;
            changes.truncate(30);
            changes.push(format!("  ... and {more} more lines"));
        }
        report.push(format!("{name}:\n{}", changes.join("\n")));
    }
    if report.is_empty() {
        return Ok(());
    }
    Err(Failure::new(
        format!("the public interface changed:\n{}", report.join("\n")),
        "if this is wanted, run `cargo xtask interface --accept` and keep the new interface.txt in the same change",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_public_item_fails_until_accepted() {
        let root = util::tests::folder("interface");
        let lib = root.join("crates/a/src/lib.rs");
        util::write(&lib, "mod part;\npub struct S { pub x: u32, y: u32 }\nimpl S { pub fn get(&self) -> u32 { 0 } }")
            .unwrap();
        util::write(&root.join("crates/a/src/part.rs"), "pub fn inner() {}\nfn private() {}").unwrap();
        check(&root).unwrap_err();
        accept(&root).unwrap();
        check(&root).unwrap();
        let listed = list(&root.join("crates/a")).unwrap();
        assert!(listed.contains("struct S { x: u32, .. }"), "{listed}");
        assert!(listed.contains("fn get(&self) -> u32"), "{listed}");
        assert!(listed.contains("part::fn inner()"), "{listed}");
        assert!(!listed.contains("private"), "{listed}");

        // What is derived, what a constant holds and what a macro is given count too.
        let more = "#[derive(Clone)]\npub struct T;\npub const N: u32 = 7;\nimpl_for!(u8, u16);";
        util::write(&root.join("crates/a/src/part.rs"), &format!("pub fn inner() {{}}\n{more}")).unwrap();
        let listed = list(&root.join("crates/a")).unwrap();
        for line in ["struct part::T derives(Clone)", "const part::N: u32 = 7", "call part::impl_for!(u8, u16)"] {
            assert!(listed.contains(line), "{line}: {listed}");
        }

        util::write(&root.join("crates/a/src/part.rs"), "pub fn inner(n: u8) {}").unwrap();
        let message = check(&root).unwrap_err().what;
        assert!(message.contains("+ part::fn inner(n: u8)"), "{message}");
        assert!(message.contains("- part::fn inner()"), "{message}");
    }
}

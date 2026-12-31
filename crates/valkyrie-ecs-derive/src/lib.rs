//! `#[derive(Component)]`: describes a struct of plain fields to `valkyrie-ecs`. Use it through
//! `valkyrie_ecs::Component`, which documents the attributes and has examples.
#![forbid(unsafe_code)]

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::ext::IdentExt;
use syn::{
    Attribute, Data, DeriveInput, Expr, Fields, GenericArgument, Lit, LitStr, Meta, PathArguments, Type,
    parse_macro_input,
};

/// Implements `valkyrie_ecs::Component` for a struct with named fields, or a unit struct used
/// as a tag.
///
/// Every struct and field needs a doc comment, and every number needs
/// `#[field(units = "...")]`, so that agents can read what a value means.
#[proc_macro_derive(Component, attributes(component, field))]
pub fn derive_component(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input).unwrap_or_else(|e| e.to_compile_error()).into()
}

fn docs(attributes: &[Attribute]) -> String {
    let lines: Vec<String> = attributes
        .iter()
        .filter_map(|a| match &a.meta {
            Meta::NameValue(pair) if pair.path.is_ident("doc") => match &pair.value {
                Expr::Lit(lit) => match &lit.lit {
                    Lit::Str(text) => Some(text.value().trim().to_string()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
        .collect();
    lines.join(" ").trim().to_string()
}

/// True for numbers, and arrays and lists of numbers: the fields that have a unit.
fn is_number(ty: &Type) -> bool {
    match ty {
        Type::Array(array) => is_number(&array.elem),
        Type::Path(path) => {
            let Some(last) = path.path.segments.last() else { return false };
            if let PathArguments::AngleBracketed(arguments) = &last.arguments {
                let inside = arguments.args.iter().any(|a| matches!(a, GenericArgument::Type(t) if is_number(t)));
                return last.ident == "List" && inside;
            }
            ["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "f32", "f64"].iter().any(|n| last.ident == n)
        }
        _ => false,
    }
}

fn expand(input: &DeriveInput) -> syn::Result<Tokens> {
    let name = &input.ident;
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(&input.generics, "a component cannot be generic"));
    }
    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => named.named.iter().collect(),
            Fields::Unit => Vec::new(),
            Fields::Unnamed(_) => {
                return Err(syn::Error::new_spanned(name, "name the fields: agents address them by name"));
            }
        },
        _ => return Err(syn::Error::new_spanned(name, "only a struct can be a component")),
    };

    let mut stable_name = name.to_string();
    let mut version = 1u32;
    for attribute in input.attrs.iter().filter(|a| a.path().is_ident("component")) {
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("name") {
                stable_name = meta.value()?.parse::<LitStr>()?.value();
                Ok(())
            } else if meta.path.is_ident("version") {
                version = meta.value()?.parse::<syn::LitInt>()?.base10_parse()?;
                Ok(())
            } else {
                Err(meta.error("expected `name` or `version`"))
            }
        })?;
    }
    let valid = stable_name.starts_with(|c: char| c.is_ascii_alphabetic())
        && stable_name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid || version == 0 {
        return Err(syn::Error::new_spanned(name, "the name is letters, digits and `_`; versions start at 1"));
    }
    let description = docs(&input.attrs);
    if description.is_empty() {
        return Err(syn::Error::new_spanned(name, "say what this component is in a doc comment"));
    }

    let mut infos = Vec::new();
    let mut idents = Vec::new();
    for field in &fields {
        let ident = field.ident.as_ref().expect("named");
        let ty = &field.ty;
        let text = docs(&field.attrs);
        if text.is_empty() {
            return Err(syn::Error::new_spanned(ident, "say what this field is in a doc comment"));
        }
        let mut units = None;
        let mut min = quote!(None);
        let mut max = quote!(None);
        for attribute in field.attrs.iter().filter(|a| a.path().is_ident("field")) {
            attribute.parse_nested_meta(|meta| {
                if meta.path.is_ident("units") {
                    units = Some(meta.value()?.parse::<LitStr>()?.value());
                } else if meta.path.is_ident("min") {
                    let value: Expr = meta.value()?.parse()?;
                    min = quote!(Some((#value) as f64));
                } else if meta.path.is_ident("max") {
                    let value: Expr = meta.value()?.parse()?;
                    max = quote!(Some((#value) as f64));
                } else {
                    return Err(meta.error("expected `units`, `min` or `max`"));
                }
                Ok(())
            })?;
        }
        if units.is_none() && is_number(ty) {
            return Err(syn::Error::new_spanned(
                ident,
                "add #[field(units = \"m\")], or units = \"1\" for a number without a unit",
            ));
        }
        let units = units.unwrap_or_default();
        // `r#type` is written `type` in files.
        let label = ident.unraw().to_string();
        if !label.is_ascii() {
            return Err(syn::Error::new_spanned(ident, "a field name is ASCII letters, digits and `_`"));
        }
        infos.push(quote! {
            ::valkyrie_ecs::FieldInfo {
                name: #label,
                docs: #text,
                kind: <#ty as ::valkyrie_ecs::Field>::KIND,
                units: #units,
                min: #min,
                max: #max,
            }
        });
        idents.push(ident.clone());
    }
    let indices: Vec<usize> = (0..idents.len()).collect();

    Ok(quote! {
        #[automatically_derived]
        impl ::valkyrie_ecs::Component for #name {
            const NAME: &'static str = #stable_name;
            const VERSION: u32 = #version;
            const DOCS: &'static str = #description;
            const FIELDS: &'static [::valkyrie_ecs::FieldInfo] = &[#(#infos),*];

            #[allow(unused_variables)]
            fn get_field(&self, index: usize, stores: &::valkyrie_ecs::Stores) -> Option<::valkyrie_ecs::Value> {
                match index {
                    #(#indices => Some(::valkyrie_ecs::Field::to_value(&self.#idents, stores)),)*
                    _ => None,
                }
            }

            #[allow(unused_variables)]
            fn set_field(
                &mut self,
                index: usize,
                value: &::valkyrie_ecs::Value,
                stores: &mut ::valkyrie_ecs::Stores,
            ) -> bool {
                match index {
                    #(#indices => match ::valkyrie_ecs::Field::from_value(value, stores) {
                        Some(v) => {
                            self.#idents = v;
                            true
                        }
                        None => false,
                    },)*
                    _ => false,
                }
            }

            #[allow(unused_variables)]
            fn field_bytes(column: &[Self], index: usize, out: &mut ::std::vec::Vec<u8>) {
                match index {
                    #(#indices => ::valkyrie_ecs::column_bytes(column, out, |c: &Self| &c.#idents),)*
                    _ => {}
                }
            }

            #[allow(unused_variables)]
            fn set_column_bytes(column: &mut [Self], index: usize, new: &[u8], old: &[u8]) -> bool {
                match index {
                    #(#indices => ::valkyrie_ecs::column_from_bytes(column, new, old, |c: &mut Self| &mut c.#idents),)*
                    _ => false,
                }
            }

            #[allow(unused_variables)]
            fn set_field_bytes(&mut self, index: usize, bytes: &[u8]) -> bool {
                match index {
                    #(#indices => match ::valkyrie_ecs::Field::from_bytes(bytes) {
                        Some(v) => {
                            self.#idents = v;
                            true
                        }
                        None => false,
                    },)*
                    _ => false,
                }
            }

            #[allow(unused_variables)]
            fn hash_fields(&self, stores: &::valkyrie_ecs::Stores, hasher: &mut ::valkyrie_ecs::Hasher64) {
                #(::valkyrie_ecs::Field::hash(&self.#idents, stores, hasher);)*
            }

            #[allow(unused_variables)]
            fn mark_handles(&self, marks: &mut ::valkyrie_ecs::Marks) {
                #(::valkyrie_ecs::Field::mark(&self.#idents, marks);)*
            }
        }
    })
}

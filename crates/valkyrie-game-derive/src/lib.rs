//! `#[component]` and `#[system]` for game code. Use them through `valkyrie_game`, which
//! documents them and has examples.
#![forbid(unsafe_code)]

use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::{format_ident, quote};
use syn::ext::IdentExt;
use syn::parse::Parser;
use syn::{Attribute, Data, DeriveInput, Expr, Fields, FnArg, ItemFn, Lit, LitStr, Meta, parse_macro_input};

/// Makes a struct of plain fields a component of a game, or a view of one of the engine's
/// with `#[component(engine = "Velocity")]`.
#[proc_macro_attribute]
pub fn component(attribute: TokenStream, item: TokenStream) -> TokenStream {
    let input = parse_macro_input!(item as DeriveInput);
    expand_component(attribute.into(), input).unwrap_or_else(|e| e.to_compile_error()).into()
}

/// Makes a function a system of the game: `#[system(stage = "post_physics", after = "drive")]`.
#[proc_macro_attribute]
pub fn system(attribute: TokenStream, item: TokenStream) -> TokenStream {
    let function = parse_macro_input!(item as ItemFn);
    expand_system(attribute.into(), function).unwrap_or_else(|e| e.to_compile_error()).into()
}

fn docs(attributes: &[Attribute]) -> String {
    let lines = attributes.iter().filter_map(|a| match &a.meta {
        Meta::NameValue(pair) if pair.path.is_ident("doc") => match &pair.value {
            Expr::Lit(lit) => match &lit.lit {
                Lit::Str(text) => Some(text.value().trim().to_string()),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    });
    lines.collect::<Vec<_>>().join(" ").trim().to_string()
}

/// True for numbers and arrays of numbers, which need a unit.
fn is_number(ty: &syn::Type) -> bool {
    match ty {
        syn::Type::Array(array) => is_number(&array.elem),
        syn::Type::Path(path) => path.path.segments.last().is_some_and(|last| {
            ["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64", "f32", "f64"].iter().any(|n| last.ident == n)
        }),
        _ => false,
    }
}

struct FieldAttributes {
    units: Option<String>,
    min: Tokens,
    max: Tokens,
    default: Option<Expr>,
}

fn field_attributes(attributes: &[Attribute]) -> syn::Result<FieldAttributes> {
    let mut found = FieldAttributes { units: None, min: quote!(None), max: quote!(None), default: None };
    for attribute in attributes.iter().filter(|a| a.path().is_ident("field")) {
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("units") {
                found.units = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.path.is_ident("min") {
                let value: Expr = meta.value()?.parse()?;
                found.min = quote!(Some((#value) as f64));
            } else if meta.path.is_ident("max") {
                let value: Expr = meta.value()?.parse()?;
                found.max = quote!(Some((#value) as f64));
            } else if meta.path.is_ident("default") {
                found.default = Some(meta.value()?.parse()?);
            } else {
                return Err(meta.error("expected `units`, `min`, `max` or `default`"));
            }
            Ok(())
        })?;
    }
    Ok(found)
}

fn expand_component(attribute: Tokens, mut input: DeriveInput) -> syn::Result<Tokens> {
    let name = input.ident.clone();
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(&input.generics, "a component cannot be generic"));
    }
    let mut stable_name = name.to_string();
    let mut engine = false;
    let mut version = 1u32;
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("engine") {
            stable_name = meta.value()?.parse::<LitStr>()?.value();
            engine = true;
        } else if meta.path.is_ident("name") {
            stable_name = meta.value()?.parse::<LitStr>()?.value();
        } else if meta.path.is_ident("version") {
            version = meta.value()?.parse::<syn::LitInt>()?.base10_parse()?;
        } else {
            return Err(meta.error("expected `engine`, `name` or `version`"));
        }
        Ok(())
    });
    parser.parse2(attribute)?;

    let description = docs(&input.attrs);
    if description.is_empty() && !engine {
        return Err(syn::Error::new_spanned(&name, "say what this component is in a doc comment"));
    }
    let Data::Struct(data) = &mut input.data else {
        return Err(syn::Error::new_spanned(&name, "only a struct can be a component"));
    };
    let mut definitions = Vec::new();
    let mut shapes = Vec::new();
    let mut idents = Vec::new();
    let mut types = Vec::new();
    let mut defaults = Vec::new();
    let fields = match &mut data.fields {
        Fields::Named(named) => named.named.iter_mut().collect(),
        Fields::Unit => Vec::new(),
        Fields::Unnamed(_) => {
            return Err(syn::Error::new_spanned(&name, "name the fields: the engine matches them by name"));
        }
    };
    for field in fields {
        let ident = field.ident.clone().expect("named");
        if let Some(cfg) = field.attrs.iter().find(|a| a.path().is_ident("cfg")) {
            let message = "a field cannot be left out with #[cfg]: write the component twice, each under one #[cfg]";
            return Err(syn::Error::new_spanned(cfg, message));
        }
        let ty = field.ty.clone();
        let text = docs(&field.attrs);
        let found = field_attributes(&field.attrs)?;
        field.attrs.retain(|a| !a.path().is_ident("field"));
        let label = ident.unraw().to_string();
        if !engine {
            if text.is_empty() {
                return Err(syn::Error::new_spanned(&ident, "say what this field is in a doc comment"));
            }
            if found.units.is_none() && is_number(&ty) {
                return Err(syn::Error::new_spanned(
                    &ident,
                    "add #[field(units = \"m\")], or units = \"1\" for a number without a unit",
                ));
            }
        }
        let default = match &found.default {
            Some(value) => quote!(#value),
            None => quote!(::core::default::Default::default()),
        };
        let units = found.units.unwrap_or_default();
        let (min, max) = (found.min, found.max);
        definitions.push(quote! {{
            let value: #ty = #default;
            let mut default = ::std::vec![0u8; <#ty as ::valkyrie_game::Field>::KIND.size()];
            ::valkyrie_game::Field::put(&value, &mut default);
            ::valkyrie_game::abi::FieldDef {
                name: #label.into(),
                docs: #text.into(),
                kind: <#ty as ::valkyrie_game::Field>::KIND,
                units: #units.into(),
                min: #min,
                max: #max,
                default,
            }
        }});
        shapes.push(quote!((#label, <#ty as ::valkyrie_game::Field>::KIND)));
        defaults.push(quote!(#ident: #default));
        idents.push(ident);
        types.push(ty);
    }
    let indices: Vec<usize> = (0..idents.len()).collect();
    let define = if engine {
        quote!(None)
    } else {
        quote! {
            Some(::valkyrie_game::abi::ComponentDef {
                name: #stable_name.into(),
                version: #version,
                docs: #description.into(),
                fields: ::std::vec![#(#definitions),*],
            })
        }
    };
    // Braces also make a unit struct, and are what an empty braced one needs.
    let build_default = quote!(#name { #(#defaults),* });

    Ok(quote! {
        #[derive(Clone, Copy, PartialEq, Debug)]
        #input

        #[automatically_derived]
        impl ::core::default::Default for #name {
            fn default() -> Self {
                #build_default
            }
        }

        #[automatically_derived]
        impl ::valkyrie_game::Component for #name {
            const NAME: &'static str = #stable_name;
            const FIELDS: &'static [(&'static str, ::valkyrie_game::abi::Kind)] = &[#(#shapes),*];

            fn define() -> Option<::valkyrie_game::abi::ComponentDef> {
                #define
            }

            #[allow(unused_variables)]
            fn put(&self, field: usize, out: &mut [u8]) {
                match field {
                    #(#indices => ::valkyrie_game::Field::put(&self.#idents, out),)*
                    _ => {}
                }
            }

            #[allow(unused_variables)]
            fn take(&mut self, field: usize, bytes: &[u8]) {
                match field {
                    #(#indices => self.#idents = <#types as ::valkyrie_game::Field>::take(bytes),)*
                    _ => {}
                }
            }

            // One loop for each field, so that the field is chosen once for a column and the
            // compiler sees the size of its values.
            #[allow(unused_variables)]
            fn put_column(values: &[Self], field: usize, out: &mut [u8]) {
                match field {
                    #(#indices => {
                        const SIZE: usize = <#types as ::valkyrie_game::Field>::KIND.size();
                        for (value, out) in values.iter().zip(out.as_chunks_mut::<SIZE>().0) {
                            ::valkyrie_game::Field::put(&value.#idents, out);
                        }
                    })*
                    _ => {}
                }
            }

            #[allow(unused_variables)]
            fn take_column(values: &mut [Self], field: usize, bytes: &[u8]) {
                match field {
                    #(#indices => {
                        const SIZE: usize = <#types as ::valkyrie_game::Field>::KIND.size();
                        for (value, bytes) in values.iter_mut().zip(bytes.as_chunks::<SIZE>().0) {
                            value.#idents = <#types as ::valkyrie_game::Field>::take(bytes);
                        }
                    })*
                    _ => {}
                }
            }
        }
    })
}

fn expand_system(attribute: Tokens, mut function: ItemFn) -> syn::Result<Tokens> {
    let name = function.sig.ident.clone();
    if !function.sig.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(&function.sig.generics, "a system cannot be generic"));
    }
    let label = name.unraw().to_string();
    let mut stage = String::from("game");
    let mut after = Vec::new();
    let mut before = Vec::new();
    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("stage") {
            stage = meta.value()?.parse::<LitStr>()?.value();
        } else if meta.path.is_ident("after") {
            after.push(meta.value()?.parse::<LitStr>()?.value());
        } else if meta.path.is_ident("before") {
            before.push(meta.value()?.parse::<LitStr>()?.value());
        } else {
            return Err(meta.error("expected `stage`, `after` or `before`"));
        }
        Ok(())
    });
    parser.parse2(attribute)?;

    if let Some(FnArg::Receiver(receiver)) = function.sig.inputs.first() {
        return Err(syn::Error::new_spanned(receiver, "a system is a plain function"));
    }
    let inner = format_ident!("__vk_system_{}", name.unraw());
    function.sig.ident = inner.clone();
    let visibility = std::mem::replace(&mut function.vis, syn::Visibility::Inherited);

    Ok(quote! {
        #function

        // With braces, so that the name stays free for a variable: `for crash in crashes`
        // inside `fn crash` would otherwise be a pattern naming this type.
        #[allow(non_camel_case_types)]
        #visibility struct #name {}

        #[automatically_derived]
        impl ::valkyrie_game::GameSystem for #name {
            fn define(&self) -> ::valkyrie_game::abi::SystemDef {
                let mut def = ::valkyrie_game::describe(#inner);
                def.name = #label.into();
                def.stage = #stage.into();
                def.after = ::std::vec![#(#after.into()),*];
                def.before = ::std::vec![#(#before.into()),*];
                def
            }

            fn run(&self, input: &[u8]) -> ::valkyrie_game::Result<::std::vec::Vec<u8>> {
                ::valkyrie_game::run(#inner, &::valkyrie_game::GameSystem::define(self), input)
            }
        }
    })
}

//! `t!` puts every translation of a text into the program at compile time.
//!
//! The text in the source is English and doubles as the key into `locales/*.json`. A translation with different
//! placeholders from the English text does not compile, and choosing a language at run time costs one comparison.

use proc_macro2::{Span, TokenStream};
use quote::quote;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;
use syn::parse::{Parse, ParseStream};
use syn::{LitStr, Token};

/// The key that holds the language's own name, such as "Tiếng Việt".
const NAME: &str = "@name";

struct Locale {
    code: String,
    file: PathBuf,
    texts: BTreeMap<String, String>,
}

fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../locales")
}

/// Every language besides English, in a fixed order. Its place in this list, plus one, is its number.
fn locales() -> Result<&'static [Locale], String> {
    static ALL: OnceLock<Result<Vec<Locale>, String>> = OnceLock::new();
    let read = || {
        let dir = folder();
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .collect();
        files.sort();
        let one = |file: PathBuf| {
            let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
            let bytes = std::fs::read(&file).map_err(|e| fail(&e))?;
            let texts = serde_json::from_slice(&bytes).map_err(|e| fail(&e))?;
            let code = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            Ok(Locale { code, texts, file })
        };
        files.into_iter().map(one).collect()
    };
    ALL.get_or_init(read).as_deref().map_err(Clone::clone)
}

struct Text {
    english: LitStr,
    values: TokenStream,
}

impl Parse for Text {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let english = input.parse()?;
        if !input.is_empty() {
            input.parse::<Token![,]>()?;
        }
        Ok(Self { english, values: input.parse()? })
    }
}

/// `t!("Close")` is a `&'static str`; `t!("Close {name}")` and `t!("Close {}", name)` are a `String`.
#[proc_macro]
pub fn t(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let text = syn::parse_macro_input!(input as Text);
    let locales = match locales() {
        Ok(all) => all,
        Err(e) => return syn::Error::new(Span::call_site(), e).to_compile_error().into(),
    };
    let (english, values) = (&text.english, &text.values);
    let key = english.value();
    let filled = !values.is_empty() || key.replace("{{", "").contains('{');
    let one = |text: &LitStr| match filled {
        true => quote!(::std::format!(#text, #values)),
        false => quote!(#text),
    };
    let arms = locales.iter().enumerate().filter_map(|(i, locale)| {
        // The span of the English text, so that `{name}` finds the same variable.
        let said = LitStr::new(locale.texts.get(&key)?, english.span());
        let (number, said) = (i as u8 + 1, one(&said));
        Some(quote!(#number => #said,))
    });
    let fallback = one(english);
    quote!(match ::x_agents_lang::current() { #(#arms)* _ => #fallback }).into()
}

/// All languages as `[(code, name)]`, English first. Reads the files again whenever one changes.
#[proc_macro]
pub fn languages(_: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let locales = match locales() {
        Ok(all) => all,
        Err(e) => return syn::Error::new(Span::call_site(), e).to_compile_error().into(),
    };
    let all = locales.iter().map(|locale| {
        let (code, name) = (&locale.code, locale.texts.get(NAME).unwrap_or(&locale.code));
        quote!((#code, #name),)
    });
    quote!(&[("en", "English"), #(#all)*]).into()
}

/// Put once in every crate that uses `t!`: the compiler then builds it again when a translation changes.
#[proc_macro]
pub fn watch(_: proc_macro::TokenStream) -> proc_macro::TokenStream {
    let files = locales().unwrap_or_default().iter().map(|l| l.file.to_string_lossy().into_owned());
    quote!(const _: &[&[u8]] = &[#(include_bytes!(#files)),*];).into()
}

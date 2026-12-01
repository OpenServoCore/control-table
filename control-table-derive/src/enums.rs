use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Fields, Ident};

pub fn expand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let enum_ty = &input.ident;

    check_repr_u8(&input.attrs, enum_ty.span())?;

    let Data::Enum(e) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "Enum can only be derived for enums",
        ));
    };

    let mut variant_idents: Vec<&Ident> = Vec::new();
    let mut variant_names: Vec<String> = Vec::new();
    let mut default_variant: Option<&Ident> = None;
    for v in &e.variants {
        if !matches!(v.fields, Fields::Unit) {
            return Err(syn::Error::new(
                v.span(),
                "Enum derive requires unit variants only",
            ));
        }
        if v.attrs.iter().any(|a| a.path().is_ident("default")) {
            default_variant = Some(&v.ident);
        }
        variant_names.push(v.ident.to_string());
        variant_idents.push(&v.ident);
    }

    // A field needs a starting value: the `#[default]` variant, or the first.
    let Some(init) = default_variant.or_else(|| variant_idents.first().copied()) else {
        return Err(syn::Error::new(
            input.span(),
            "Enum derive requires at least one variant: a field needs a starting value",
        ));
    };

    Ok(quote! {
        // SAFETY: one byte, `#[repr(u8)]` (checked above), and the allowed
        // rule keeps every byte a table field of this type holds a variant.
        unsafe impl ::control_table::Scalar for #enum_ty {}

        // SAFETY: `ALLOWED` lists the discriminant of every variant of this
        // `#[repr(u8)]` enum, and of nothing else.
        unsafe impl ::control_table::__private::TypeRules for #enum_ty {
            const INIT: Self = Self::#init;
            const ALLOWED: ::core::option::Option<&'static [u8]> =
                ::core::option::Option::Some(&[#(Self::#variant_idents as u8),*]);
            const MASK: ::core::option::Option<u32> = ::core::option::Option::None;
            const KIND: ::control_table::descriptor::FieldKind =
                ::control_table::descriptor::FieldKind::Enum(&[
                    #(::control_table::descriptor::EnumVariant {
                        name: #variant_names,
                        value: Self::#variant_idents as u8,
                    }),*
                ]);
        }
    })
}

fn check_repr_u8(attrs: &[Attribute], enum_span: proc_macro2::Span) -> syn::Result<()> {
    let mut has_u8 = false;
    for a in attrs {
        if !a.path().is_ident("repr") {
            continue;
        }
        a.parse_nested_meta(|m| {
            if m.path.is_ident("u8") {
                has_u8 = true;
                Ok(())
            } else {
                Err(m.error("Enum derive requires #[repr(u8)]"))
            }
        })?;
    }
    if !has_u8 {
        return Err(syn::Error::new(
            enum_span,
            "Enum derive requires #[repr(u8)]",
        ));
    }
    Ok(())
}

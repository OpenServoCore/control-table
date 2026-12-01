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

    let new_variant = default_variant.or_else(|| variant_idents.first().copied());
    // An enum with no variants gets neither `new()` nor `TypeRules`, so it
    // cannot be a field: a field needs a starting value.
    let new_impl = new_variant.map(|v| {
        quote! {
            #[allow(clippy::new_without_default)]
            impl #enum_ty {
                /// Returns the `#[default]` variant, or the first variant.
                pub const fn new() -> Self {
                    Self::#v
                }
            }

            // SAFETY: `ALLOWED` lists every variant of this `#[repr(u8)]`
            // enum, as for `HasAllowed`.
            unsafe impl ::control_table::__private::TypeRules for #enum_ty {
                const INIT: Self = Self::#v;
                const ALLOWED: ::core::option::Option<&'static [u8]> =
                    ::core::option::Option::Some(<Self>::ALLOWED);
                const MASK: ::core::option::Option<u32> = ::core::option::Option::None;
                const KIND: ::control_table::descriptor::FieldKind =
                    ::control_table::descriptor::FieldKind::Enum(
                        <Self as ::control_table::HasAllowed>::VARIANTS,
                    );
            }
        }
    });

    Ok(quote! {
        impl #enum_ty {
            /// The discriminant of every variant, in declaration order.
            pub const ALLOWED: &'static [u8] = &[
                #(Self::#variant_idents as u8),*
            ];
        }

        // SAFETY: `#[repr(u8)]` (checked above), and `ALLOWED` lists every
        // variant's discriminant.
        unsafe impl ::control_table::HasAllowed for #enum_ty {
            const ALLOWED: &'static [u8] = <Self>::ALLOWED;
            const VARIANTS: &'static [::control_table::descriptor::EnumVariant] = &[
                #(::control_table::descriptor::EnumVariant {
                    name: #variant_names,
                    value: Self::#variant_idents as u8,
                }),*
            ];
        }

        // SAFETY: one byte, and the allowed rule keeps every byte a table
        // field of this type holds a variant.
        unsafe impl ::control_table::Scalar for #enum_ty {}

        #new_impl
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

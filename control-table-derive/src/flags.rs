use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, Type};

const NOT_BITFLAGS: &str = "`Flags` can only be derived for the struct of a `bitflags!` block. \
     Put `Flags` in the derive list inside `bitflags!`.";

pub fn expand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let ty = &input.ident;
    let Data::Struct(s) = &input.data else {
        return Err(syn::Error::new(input.span(), NOT_BITFLAGS));
    };
    let Fields::Unnamed(f) = &s.fields else {
        return Err(syn::Error::new(input.span(), NOT_BITFLAGS));
    };
    if f.unnamed.len() != 1 {
        return Err(syn::Error::new(f.span(), NOT_BITFLAGS));
    }
    let inner = &f.unnamed[0].ty;
    if !is_flags_storage(inner) {
        return Err(syn::Error::new(
            inner.span(),
            "The field of a `Flags` type must be the one `bitflags!` writes, or a `u8`, `u16`, \
             `u32`, `i8`, `i16` or `i32`. Declare the type inside `bitflags!`, or give it one \
             of those integers.",
        ));
    }
    let flags = quote!(<#ty as ::control_table::__private::Flags>);
    // A field spelled through `PublicFlags` must be the internal type that
    // `bitflags!` itself wrote for this type.
    let same_field = if is_primitive_int(inner) {
        quote!()
    } else {
        quote! {
            const _: fn(#inner) -> <#ty as ::control_table::__private::PublicFlags>::Internal = |x| x;
        }
    };
    Ok(quote! {
        #same_field

        const _: () = {
            let size = ::core::mem::size_of::<#ty>();
            assert!(
                size == ::core::mem::size_of::<#inner>()
                    && size == ::core::mem::size_of::<#flags::Bits>()
                    && ::core::mem::align_of::<#ty>() == size
                    && (size == 1 || size == 2 || size == 4),
                "A `Flags` type must be 1, 2 or 4 bytes, the size of its bits, and aligned to \
                 its size. Give it bits of `u8`, `u16` or `u32`.",
            );
        };

        // SAFETY: one field of the type's size (asserted above), a primitive
        // integer or the internal type `bitflags!` writes, which is
        // `repr(transparent)` over one. Every bit pattern is a valid value.
        unsafe impl ::control_table::Scalar for #ty {}

        // SAFETY: as above, so `ALLOWED` is `None`.
        unsafe impl ::control_table::__private::TypeRules for #ty {
            const INIT: Self = <#ty>::empty();
            const ALLOWED: ::core::option::Option<&'static [u8]> = ::core::option::Option::None;
            const MASK: ::core::option::Option<u32> = ::control_table::__private::mask_rule(
                <#ty>::all().bits() as u32,
                ::core::mem::size_of::<#ty>(),
            );
            const KIND: ::control_table::descriptor::FieldKind =
                ::control_table::descriptor::FieldKind::Flags(&{
                    const N: usize = ::control_table::__private::named_count(#flags::FLAGS);
                    let mut out = [::control_table::descriptor::FlagDesc { name: "", mask: 0 }; N];
                    let mut i = 0;
                    let mut n = 0;
                    while i < #flags::FLAGS.len() {
                        let f = &#flags::FLAGS[i];
                        if f.is_named() {
                            out[n] = ::control_table::descriptor::FlagDesc {
                                name: f.name(),
                                mask: ::control_table::__private::flag_mask(
                                    f.value().bits() as u32,
                                    ::core::mem::size_of::<#ty>(),
                                ),
                            };
                            n += 1;
                        }
                        i += 1;
                    }
                    out
                });
        }
    })
}

/// A primitive integer of 1, 2 or 4 bytes, or the
/// `<X as ::bitflags::__private::PublicFlags>::Internal` field that
/// `bitflags!` writes. That internal type is `repr(transparent)` over the
/// bits, which is what makes the type `Scalar`. Any other field could hold
/// bytes that are not a valid value.
fn is_flags_storage(ty: &Type) -> bool {
    if is_primitive_int(ty) {
        return true;
    }
    let Type::Path(tp) = ty else { return false };
    let segs: Vec<String> = tp
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    tp.qself.is_some()
        && segs.last().is_some_and(|s| s == "Internal")
        && segs.iter().any(|s| s == "PublicFlags")
}

fn is_primitive_int(ty: &Type) -> bool {
    let Type::Path(tp) = ty else { return false };
    tp.path.get_ident().is_some_and(|i| {
        matches!(
            i.to_string().as_str(),
            "u8" | "u16" | "u32" | "i8" | "i16" | "i32"
        )
    })
}

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, Type};

const SHAPE: &str = "`Flags` is derived on a struct that holds one integer, like \
     `pub struct Fault(u8);`. Declare the struct outside `bitflags!` and give it its flags with \
     `bitflags! { impl Fault: u8 { ... } }`. The integer is a `u8`, `u16`, `u32`, `i8`, `i16` \
     or `i32`.";

pub fn expand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let ty = &input.ident;
    let Data::Struct(s) = &input.data else {
        return Err(syn::Error::new(input.span(), SHAPE));
    };
    let Fields::Unnamed(f) = &s.fields else {
        return Err(syn::Error::new(input.span(), SHAPE));
    };
    if f.unnamed.len() != 1 {
        return Err(syn::Error::new(f.span(), SHAPE));
    }
    // The struct `bitflags!` declares by itself has a field of a type the
    // macro keeps private, so only the user's own struct over an integer can
    // be checked here.
    let inner = &f.unnamed[0].ty;
    if !is_small_int(inner) {
        return Err(syn::Error::new(inner.span(), SHAPE));
    }
    let flags = quote!(<#ty as ::control_table::__private::Flags>);
    Ok(quote! {
        // The field is the integer its name says, and the type's bits are
        // that integer too.
        const _: fn(#inner) -> #flags::Bits = |x| x;

        const _: () = {
            let size = ::core::mem::size_of::<#ty>();
            assert!(
                size == ::core::mem::size_of::<#inner>()
                    && ::core::mem::align_of::<#ty>() == size,
                "A `Flags` type must be as large as its integer and aligned to its size.",
            );
        };

        // SAFETY: the struct is one integer of 1, 2 or 4 bytes and nothing
        // else (the size assert above), so every bit pattern is a valid
        // value and it is aligned to its size.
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

/// A primitive integer of 1, 2 or 4 bytes.
fn is_small_int(ty: &Type) -> bool {
    let Type::Path(tp) = ty else { return false };
    tp.path.get_ident().is_some_and(|i| {
        matches!(
            i.to_string().as_str(),
            "u8" | "u16" | "u32" | "i8" | "i16" | "i32"
        )
    })
}

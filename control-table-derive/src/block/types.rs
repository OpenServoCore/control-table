use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::Type;
use syn::spanned::Spanned;

/// Allowed-byte rule source and rule count, from an array's innermost element
/// type: `bool` -> `BOOL_ALLOWED`, one rule per byte; any other non-primitive
/// path type -> `<Ty as TypeRules>::ALLOWED`, one rule per byte when it is
/// `Some` (an enum) and none when it is `None` (a flags type); primitives ->
/// none.
pub(super) fn auto_enum_allowed(ty: &Type) -> Option<(TokenStream2, Option<TokenStream2>)> {
    let elem = innermost(ty);
    let Type::Path(tp) = elem else { return None };
    let path = &tp.path;
    if let Some(ident) = path.get_ident() {
        let name = ident.to_string();
        if name == "bool" {
            return Some((quote!(::control_table::__private::BOOL_ALLOWED), None));
        }
        if is_primitive(&name) {
            return None;
        }
    }
    let rules = quote!(<#path as ::control_table::__private::TypeRules>);
    Some((
        quote!(match #rules::ALLOWED {
            ::core::option::Option::Some(a) => a,
            ::core::option::Option::None => &[],
        }),
        Some(quote!(match #rules::ALLOWED {
            ::core::option::Option::Some(_) => ::core::mem::size_of::<#ty>(),
            ::core::option::Option::None => 0,
        })),
    ))
}

/// An array's innermost element type, through `macro_rules` groups.
pub(super) fn innermost(ty: &Type) -> &Type {
    match ty {
        Type::Array(arr) => innermost(&arr.elem),
        Type::Group(g) => innermost(&g.elem),
        Type::Paren(p) => innermost(&p.elem),
        _ => ty,
    }
}

/// The innermost element type when it is neither a primitive nor `bool`:
/// an `Enum` or `Flags` type, dispatched through `TypeRules`.
pub(super) fn non_primitive_elem(ty: &Type) -> Option<&Type> {
    let elem = innermost(ty);
    match elem {
        Type::Path(tp) => match tp.path.get_ident() {
            Some(i) if is_primitive(&i.to_string()) || i == "bool" => None,
            _ => Some(elem),
        },
        _ => None,
    }
}

/// As [`non_primitive_elem`], for a field that is not an array.
pub(super) fn non_primitive_scalar(ty: &Type) -> Option<&Type> {
    match ungroup(ty) {
        Type::Array(_) => None,
        _ => non_primitive_elem(ty),
    }
}

/// `ty` without the groups and parentheses a `macro_rules` `$t:ty` adds.
pub(super) fn ungroup(ty: &Type) -> &Type {
    match ty {
        Type::Group(g) => ungroup(&g.elem),
        Type::Paren(p) => ungroup(&p.elem),
        _ => ty,
    }
}

/// The integer element type of an `as = Type` field.
pub(super) fn int_elem(ty: &Type) -> Option<&Type> {
    let elem = innermost(ty);
    let Type::Path(tp) = elem else { return None };
    let i = tp.path.get_ident()?;
    matches!(
        i.to_string().as_str(),
        "u8" | "u16" | "u32" | "i8" | "i16" | "i32"
    )
    .then_some(elem)
}

/// `as_ty` in the array shape of `ty`: `[u16; 4]` and `Gains` give
/// `[Gains; 4]`.
pub(super) fn as_shape(ty: &Type, as_ty: &Type) -> TokenStream2 {
    match ty {
        Type::Array(arr) => {
            let inner = as_shape(&arr.elem, as_ty);
            let len = &arr.len;
            quote!([#inner; #len])
        }
        Type::Group(g) => as_shape(&g.elem, as_ty),
        _ => quote!(#as_ty),
    }
}

/// A block field's starting value: primitives zero, arrays repeat, any other
/// type its `TypeRules::INIT`.
pub(super) fn field_init_for_type(ty: &Type) -> TokenStream2 {
    match ty {
        Type::Array(arr) => {
            let inner = field_init_for_type(&arr.elem);
            let len = &arr.len;
            return quote!([#inner; #len]);
        }
        Type::Group(g) => return field_init_for_type(&g.elem),
        _ => {}
    }
    if non_primitive_elem(ty).is_some() {
        return quote!(<#ty as ::control_table::__private::TypeRules>::INIT);
    }
    default_init_for_type(ty)
}

/// The integer primitives the derive recognizes: zero-initialized in the
/// generated `new()` ([`default_init_for_type`]) and, with f32/f64, the set that
/// carries no auto-enum rule ([`is_primitive`]). One list so a new width can't be
/// added to one consumer and forgotten in the other.
pub(super) const PRIMITIVE_INTS: &[&str] = &[
    "u8", "u16", "u32", "u64", "u128", "i8", "i16", "i32", "i64", "i128",
];

pub(super) fn is_primitive(name: &str) -> bool {
    PRIMITIVE_INTS.contains(&name) || matches!(name, "f32" | "f64")
}

/// A primitive, `bool`, or an array of them with a literal length: a type
/// that means the same in any module. A length that names a constant does
/// not, so such an array is spelled through `FieldType`.
pub(super) fn is_primitive_type(ty: &Type) -> bool {
    match ty {
        Type::Array(arr) => matches!(&arr.len, syn::Expr::Lit(_)) && is_primitive_type(&arr.elem),
        Type::Path(tp) => tp
            .path
            .get_ident()
            .is_some_and(|i| is_primitive(&i.to_string()) || i == "bool"),
        _ => false,
    }
}

/// Descriptor `kind` token for a field type. An array has the kind of its
/// innermost element. `bool` is Bool, unsigned integers are Uint, signed ones
/// Int, floats Float, and any other path type gives
/// `<Ty as TypeRules>::KIND`, which is `Enum` or `Flags`.
pub(super) fn field_kind(ty: &Type) -> TokenStream2 {
    let elem = innermost(ty);
    let kind = |k: &str| {
        let k = quote::format_ident!("{}", k);
        quote!(::control_table::descriptor::FieldKind::#k)
    };
    if let Type::Path(tp) = elem
        && let Some(ident) = tp.path.get_ident()
    {
        match ident.to_string().as_str() {
            "bool" => return kind("Bool"),
            "u8" | "u16" | "u32" | "u64" | "u128" => return kind("Uint"),
            "i8" | "i16" | "i32" | "i64" | "i128" => return kind("Int"),
            "f32" | "f64" => return kind("Float"),
            _ => {}
        }
    }
    quote!(<#elem as ::control_table::__private::TypeRules>::KIND)
}

/// Type-driven default for the auto-emitted `new()`. Primitives get their
/// zero value; arrays recurse; anything else falls through to `<Ty>::new()`,
/// which requires the field type to expose a `const fn new`.
pub(crate) fn default_init_for_type(ty: &Type) -> TokenStream2 {
    if let Type::Array(arr) = ty {
        let inner = default_init_for_type(&arr.elem);
        let len = &arr.len;
        return quote!([#inner; #len]);
    }
    if let Type::Path(tp) = ty
        && let Some(ident) = tp.path.get_ident()
    {
        let name = ident.to_string();
        if name == "bool" {
            return quote!(false);
        }
        if PRIMITIVE_INTS.contains(&name.as_str()) {
            return quote!(0);
        }
        if matches!(name.as_str(), "f32" | "f64") {
            return quote!(0.0);
        }
    }
    quote!(<#ty>::new())
}

/// A `#[ct_section(skip)]` or `#[ct_table(skip)]` field is reserved bytes:
/// an integer or an array of integers. Any other type could have padding,
/// which a read of the register map would expose.
pub(crate) fn check_reserved(ty: &Type) -> syn::Result<()> {
    let elem = innermost(ty);
    let is_int = matches!(elem, Type::Path(tp)
        if tp.path.get_ident().is_some_and(|i| PRIMITIVE_INTS.contains(&i.to_string().as_str())));
    if is_int {
        Ok(())
    } else {
        Err(syn::Error::new(
            ty.span(),
            "A skipped field is reserved bytes. Its type must be an integer or an array of \
             integers, like `[u8; 6]`.",
        ))
    }
}

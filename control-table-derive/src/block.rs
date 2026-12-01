use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Expr, Fields, Ident, Type};

mod attrs;
mod hooks;
mod rules;
mod types;

use attrs::*;
use hooks::*;
use rules::*;
use types::*;
pub(crate) use types::{check_reserved, default_init_for_type};

pub fn expand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let struct_ty = &input.ident;

    crate::common::check_repr(&input.attrs, struct_ty.span(), "Block")?;

    let Data::Struct(s) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "Block can only be derived for structs",
        ));
    };

    let Fields::Named(fields) = &s.fields else {
        return Err(syn::Error::new(
            input.span(),
            "Block requires a struct with named fields",
        ));
    };

    let hooks_trait = parse_block_attrs(&input.attrs)?;

    let mut cmp_rules: Vec<TokenStream2> = Vec::new();
    // The same rules as counts and fill statements, for a block where a field
    // type decides how many rules it has (`TypeRules::MASK`). Such a block
    // builds its compare rules in a const block.
    let mut cmp_counts: Vec<TokenStream2> = Vec::new();
    let mut cmp_fills: Vec<TokenStream2> = Vec::new();
    let mut cmp_by_type = false;
    let mut type_checks: Vec<TokenStream2> = Vec::new();
    let mut repr_impls: Vec<TokenStream2> = Vec::new();
    let mut allowed_rules: Vec<TokenStream2> = Vec::new();
    let mut allowed_counts: Vec<TokenStream2> = Vec::new();
    let mut writable: Vec<TokenStream2> = Vec::new();
    let mut field_descs: Vec<TokenStream2> = Vec::new();
    let mut size_terms: Vec<TokenStream2> = Vec::new();
    let mut new_inits: Vec<TokenStream2> = Vec::new();
    let mut kept_idents: Vec<&Ident> = Vec::new();
    let mut kept_upper: Vec<Ident> = Vec::new();
    let mut kept_index: Vec<proc_macro2::Literal> = Vec::new();
    let mut kept_tys: Vec<&Type> = Vec::new();
    let mut kept_token_tys: Vec<TokenStream2> = Vec::new();
    let mut kept_get_tys: Vec<TokenStream2> = Vec::new();
    let mut kept_as: Vec<Option<Type>> = Vec::new();
    let mut units: Vec<TokenStream2> = Vec::new();
    let mut hook_bindings: Vec<HookBinding> = Vec::new();

    for (index, field) in fields.named.iter().enumerate() {
        let name = field.ident.as_ref().unwrap();
        let ty = &field.ty;
        let attrs = parse_field_attrs(&field.attrs)?;

        units.push(quote! {
            (
                ::core::mem::offset_of!(#struct_ty, #name) as u16,
                ::core::mem::size_of::<#ty>() as u16,
                ::control_table::__private::field_unit_width::<#ty>() as u16,
            )
        });

        if let Some(hook_path) = &attrs.hook {
            let resolved = resolve_hook_path(hook_path, hooks_trait.as_ref())?;
            hook_bindings.push(HookBinding {
                field_ident: name,
                field_ty: ty,
                trait_path: resolved.0,
                method_ident: resolved.1,
            });
        }

        if let Type::Path(tp) = innermost(ty)
            && (tp.path.is_ident("usize") || tp.path.is_ident("isize"))
        {
            return Err(syn::Error::new(
                ty.span(),
                "`usize` and `isize` change size from one target to another, so the host and \
                 the device would lay the table out differently. Use a fixed-width integer \
                 like `u32`.",
            ));
        }

        let init = field_init_for_type(ty);
        new_inits.push(quote!(#name: #init));
        size_terms.push(quote!(::core::mem::size_of::<#ty>()));

        if let Some(as_ty) = &attrs.as_ty {
            let Some(int) = int_elem(ty) else {
                return Err(syn::Error::new(
                    ty.span(),
                    "`as = Type` needs an integer field. Declare the field as a `u8`, `u16`, \
                     `u32`, `i8`, `i16` or `i32`, or an array of one.",
                ));
            };
            // `get` and `set` convert through `From`, so check both ways here,
            // at the field, and not at every call.
            type_checks.push(quote! {
                const _: fn() = || {
                    fn as_needs_from_both_ways<V, I>()
                    where
                        V: ::core::convert::From<I>,
                        I: ::core::convert::From<V>,
                    {
                    }
                    as_needs_from_both_ways::<#as_ty, #int>();
                };
            });
        }

        let is_ro = matches!(attrs.access, AccessMode::Ro);
        if !attrs.compares.is_empty() && (attrs.skip || is_ro) {
            return Err(syn::Error::new(
                name.span(),
                "compare clause on a skipped or read-only field never runs (drop the compare or make the field rw)",
            ));
        }

        let within = attrs
            .compares
            .iter()
            .any(|(op, _)| matches!(op, CmpOp::Within));
        if attrs.abs && within {
            return Err(syn::Error::new(
                name.span(),
                "`within` takes no `abs` (use an `abs` ge + le pair)",
            ));
        }

        if attrs.off_pair && attrs.compares.is_empty() {
            return Err(syn::Error::new(
                name.span(),
                "`off_pair` escapes the field's compares; it has none",
            ));
        }

        if attrs.skip {
            continue;
        }

        let rel_addr = quote!(::core::mem::offset_of!(#struct_ty, #name) as u16);

        if !is_ro {
            if let Some((allowed, count)) = auto_enum_allowed(ty) {
                // One rule per byte: an array's elements are checked one by one.
                let count = count.unwrap_or_else(|| quote!(::core::mem::size_of::<#ty>()));
                allowed_counts.push(count.clone());
                allowed_rules.push(quote! {
                    {
                        let mut i = 0;
                        while i < #count {
                            out[__n] = ::control_table::__private::AllowedRule {
                                addr: #rel_addr + i as u16,
                                allowed: #allowed,
                            };
                            __n += 1;
                            i += 1;
                        }
                    }
                });
            }

            let user_bits = attrs
                .compares
                .iter()
                .any(|(op, _)| matches!(op, CmpOp::Bits));
            if let Some(elem) = non_primitive_elem(ty) {
                // A flags type's mask rule, one per element. The field's own
                // `bits` replaces it.
                cmp_by_type = true;
                if !user_bits {
                    let n = quote!(match <#elem as ::control_table::__private::TypeRules>::MASK {
                        ::core::option::Option::Some(_) => {
                            ::core::mem::size_of::<#ty>() / ::core::mem::size_of::<#elem>()
                        }
                        ::core::option::Option::None => 0,
                    });
                    cmp_counts.push(n.clone());
                    cmp_fills.push(quote! {
                        if let ::core::option::Option::Some(m) =
                            <#elem as ::control_table::__private::TypeRules>::MASK
                        {
                            let esz = ::core::mem::size_of::<#elem>();
                            let mut i = 0;
                            while i < #n {
                                out[__n] = ::control_table::__private::CmpRule {
                                    addr: #rel_addr + (i * esz) as u16,
                                    spec: ::control_table::__private::spec(
                                        esz as u8,
                                        false,
                                        false,
                                        ::control_table::__private::OP_BITS,
                                    ),
                                    val: m,
                                };
                                __n += 1;
                                i += 1;
                            }
                        }
                    });
                }
            }

            if !attrs.compares.is_empty() {
                let (width, signed) = match non_primitive_scalar(ty) {
                    Some(t) => {
                        let only_bit_rules = attrs
                            .compares
                            .iter()
                            .all(|(op, _)| matches!(op, CmpOp::Bits | CmpOp::MaxOnes));
                        if !only_bit_rules || attrs.abs || attrs.off_pair {
                            return Err(syn::Error::new(
                                name.span(),
                                "A `Flags` field takes only the `bits` and `max_ones` keys, and \
                                 an `Enum` field takes no compare keys. Remove the other keys \
                                 from this field.",
                            ));
                        }
                        type_checks.push(quote! {
                            const _: () = assert!(
                                matches!(
                                    <#t as ::control_table::__private::TypeRules>::KIND,
                                    ::control_table::descriptor::FieldKind::Flags(_)
                                ),
                                "An `Enum` field takes no compare keys. Remove `bits` and \
                                 `max_ones` from it.",
                            );
                        });
                        (quote!((::core::mem::size_of::<#t>() as u8)), false)
                    }
                    None => {
                        let (w, sg) = cmp_width_signed(ty)?;
                        (quote!(#w), sg)
                    }
                };
                let abs = attrs.abs && signed;
                // Each constant must be a value the field can hold.
                let mut check_const = |expr: &Expr, op: CmpOp| {
                    if let Expr::Reference(_) = expr {
                        return;
                    }
                    let kind = match op {
                        CmpOp::Bits => quote!(::control_table::__private::CONST_BITS),
                        CmpOp::MaxOnes => quote!(::control_table::__private::CONST_MAX_ONES),
                        _ => quote!(::control_table::__private::CONST_COMPARE),
                    };
                    type_checks.push(quote! {
                        const _: () = ::control_table::__private::assert_rule_const(
                            (#expr) as i128,
                            #width as usize,
                            #signed,
                            #abs,
                            #kind,
                        );
                    });
                };
                for (op, expr) in &attrs.compares {
                    if let CmpOp::Within = op {
                        let (lo, hi) = within_pair(expr)?;
                        check_const(lo, *op);
                        check_const(hi, *op);
                    } else {
                        check_const(expr, *op);
                    }
                }
                for (op, expr) in &attrs.compares {
                    let op_const = op.const_tokens();
                    let mut spec =
                        quote!(::control_table::__private::spec(#width, #signed, #abs, #op_const));
                    if attrs.off_pair {
                        spec.extend(quote!(| ::control_table::__private::SPEC_OFF_PAIR));
                    }
                    let val = if let CmpOp::Within = op {
                        let (lo, hi) = within_pair(expr)?;
                        let (lo_reg, lo) = build_rule_val(lo);
                        let (hi_reg, hi) = build_rule_val(hi);
                        if lo_reg {
                            spec.extend(quote!(| ::control_table::__private::SPEC_RHS_REG));
                        }
                        if hi_reg {
                            spec.extend(quote!(| ::control_table::__private::SPEC_HI_REG));
                        }
                        quote!(::control_table::__private::within((#lo) as i32, (#hi) as i32))
                    } else {
                        let (is_reg, val) = build_rule_val(expr);
                        if is_reg {
                            spec.extend(quote!(| ::control_table::__private::SPEC_RHS_REG));
                        }
                        val
                    };
                    let rule = quote! {
                        ::control_table::__private::CmpRule { addr: #rel_addr, spec: #spec, val: #val }
                    };
                    cmp_counts.push(quote!(1));
                    cmp_fills.push(quote! { out[__n] = #rule; __n += 1; });
                    cmp_rules.push(rule);
                }
            }

            writable.push(quote!((#rel_addr, ::core::mem::size_of::<#ty>() as u16)));
        }

        let name_str = name.to_string();
        let kind = field_kind(ty);
        let (min, max) = field_bounds(name, &attrs.compares, attrs.abs)?;
        let writable_flag = !is_ro;
        let elem = innermost(ty);
        field_descs.push(quote! {
            ::control_table::descriptor::FieldDesc::__new(
                #name_str,
                #rel_addr,
                ::core::mem::size_of::<#ty>() as u16,
                (::core::mem::size_of::<#ty>() / ::core::mem::size_of::<#elem>()) as u16,
                #writable_flag,
                #kind,
                #min,
                #max,
            )
        });

        kept_upper.push(Ident::new(&name.to_string().to_uppercase(), name.span()));
        kept_idents.push(name);
        let index = proc_macro2::Literal::usize_unsuffixed(index);
        // A primitive resolves in the `field` module as written; any other
        // type is named through the block so the block's imports are not
        // needed there.
        // An `as` field's token is `Field<S, Type, Int>`, both named through
        // the block too.
        kept_token_tys.push(if attrs.as_ty.is_some() {
            quote!(
                <$bty as ::control_table::__private::FieldType<#index>>::T,
                <$bty as ::control_table::__private::FieldRepr<#index>>::R
            )
        } else if is_primitive_type(ty) {
            quote!(#ty)
        } else {
            quote!(<$bty as ::control_table::__private::FieldType<#index>>::T)
        });
        if let Some(as_ty) = &attrs.as_ty {
            repr_impls.push(quote! {
                impl ::control_table::__private::FieldRepr<#index> for #struct_ty {
                    type R = #ty;
                }
            });
            kept_get_tys.push(as_shape(ty, as_ty));
        } else {
            kept_get_tys.push(quote!(#ty));
        }
        kept_index.push(index);
        kept_tys.push(ty);
        kept_as.push(attrs.as_ty.clone());
    }

    let addr_docs: Vec<String> = kept_idents
        .iter()
        .map(|f| format!("Table address of `{struct_ty}::{f}`."))
        .collect();
    let type_str = |ty: TokenStream2| {
        ty.to_string()
            .replace(" ;", ";")
            .replace(" :: ", "::")
            .replace("[ ", "[")
            .replace(" ]", "]")
    };
    let field_docs: Vec<String> = kept_idents
        .iter()
        .zip(&kept_tys)
        .zip(&kept_as)
        .map(|((f, ty), as_ty)| {
            let ty = type_str(quote!(#ty));
            match as_ty {
                Some(as_ty) => {
                    let as_ty = type_str(quote!(#as_ty));
                    format!(
                        "Field token of `{struct_ty}::{f}`, a `{ty}` that `get` and `set` \
                         treat as `{as_ty}`."
                    )
                }
                None => format!("Field token of `{struct_ty}::{f}`, a `{ty}`."),
            }
        })
        .collect();
    let n_cmp_expr = if cmp_by_type {
        quote!(0 #(+ #cmp_counts)*)
    } else {
        let n = cmp_rules.len();
        quote!(#n)
    };
    let cmp_init = if cmp_by_type {
        quote!({
            let mut out =
                [::control_table::__private::CmpRule { addr: 0, spec: 0, val: 0 }; #n_cmp_expr];
            let mut __n = 0;
            #(#cmp_fills)*
            out
        })
    } else {
        quote!([#(#cmp_rules),*])
    };
    let n_allowed = quote!(0 #(+ #allowed_counts)*);
    let allowed_init = if allowed_rules.is_empty() {
        quote!([])
    } else {
        quote!({
            let mut out =
                [::control_table::__private::AllowedRule { addr: 0, allowed: &[] }; #n_allowed];
            let mut __n = 0;
            #(#allowed_rules)*
            out
        })
    };
    let meta_macro = quote::format_ident!("__ct_block_{}", struct_ty);
    let hooks_emit = build_hooks_emit(struct_ty, &hook_bindings);

    Ok(quote! {
        // SAFETY: every list is built from this struct's own fields and
        // their offsets.
        unsafe impl ::control_table::__private::BlockLayout for #struct_ty {
            const WRITABLE: &'static [(u16, u16)] = &[#(#writable),*];

            // The rule addresses are relative to the block. A rule's register
            // side is a table address already.
            const CMP_RULES: &'static [::control_table::__private::CmpRule] = &#cmp_init;
            const ALLOWED_RULES: &'static [::control_table::__private::AllowedRule] =
                &#allowed_init;

            const FIELDS: &'static [::control_table::descriptor::FieldDesc] =
                &[#(#field_descs),*];

            // (offset, size, unit width) of every field, skipped ones included.
            const UNITS: &'static [(u16, u16, u16)] = &[#(#units),*];
        }

        #(
            impl ::control_table::__private::FieldType<#kept_index> for #struct_ty {
                type T = #kept_get_tys;
            }
        )*
        #(#repr_impls)*
        #(#type_checks)*

        #[allow(clippy::new_without_default)]
        impl #struct_ty {
            /// Returns the block with every field at its starting value.
            pub const fn new() -> Self {
                Self { #(#new_inits),* }
            }
        }

        #hooks_emit

        const _: () = {
            assert!(
                0 #(+ #size_terms)* == ::core::mem::size_of::<#struct_ty>(),
                "Block struct has repr(C) padding. Order the fields so each is naturally aligned, or add a `#[ct_field(skip)]` field where the gap is, so every byte of the register map is initialized.",
            );
        };

        // The field list, for the Section derive. A section names its block
        // by type, and `use` brings a macro along with a type of the same
        // name, so the alias below is how the section finds this macro.
        #[doc(hidden)]
        macro_rules! #meta_macro {
            (@addr_consts base = $base:expr, block_ty = $bty:path) => {
                #(
                    #[doc = #addr_docs]
                    pub const #kept_upper: u16 =
                        $base + ::core::mem::offset_of!($bty, #kept_idents) as u16;
                )*
            };
            (@field_consts base = $base:expr, block_ty = $bty:path, section_ty = $sty:path) => {
                #(
                    #[doc = #field_docs]
                    pub const #kept_upper: ::control_table::Field<$sty, #kept_token_tys> = {
                        // SAFETY: the field's table address in section `$sty`,
                        // of the field's own type.
                        unsafe {
                            ::control_table::Field::new(
                                $base + ::core::mem::offset_of!($bty, #kept_idents) as u16,
                            )
                        }
                    };
                )*
            };
        }
        #[doc(hidden)]
        #[allow(unused_imports)]
        pub(crate) use #meta_macro as #struct_ty;
    })
}

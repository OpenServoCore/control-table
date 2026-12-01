use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Expr, Fields, Ident, Path, Type, TypePath};

#[derive(Default)]
struct SectionAttrs {
    base: Option<Expr>,
    size: Option<Expr>,
    hooks: Option<Path>,
}

pub fn expand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let struct_ty = &input.ident;

    crate::common::check_repr(&input.attrs, struct_ty.span(), "Section")?;

    let Data::Struct(s) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "Section can only be derived for structs",
        ));
    };
    let Fields::Named(fields) = &s.fields else {
        return Err(syn::Error::new(
            input.span(),
            "Section requires a struct with named fields",
        ));
    };

    let attrs = parse_section_attrs(&input.attrs)?;
    let base = attrs.base.ok_or_else(|| {
        syn::Error::new(
            struct_ty.span(),
            "Section requires `#[ct_section(base = ...)]`",
        )
    })?;
    let size = attrs.size.ok_or_else(|| {
        syn::Error::new(
            struct_ty.span(),
            "Section requires `#[ct_section(size = ...)]`",
        )
    })?;
    let hooks_bound = attrs.hooks;

    let mut size_terms: Vec<TokenStream2> = Vec::new();
    let mut new_inits: Vec<TokenStream2> = Vec::new();

    let mut block_tys: Vec<&Type> = Vec::new();
    let mut block_idents: Vec<&Ident> = Vec::new();
    let mut block_aliases: Vec<Ident> = Vec::new();

    for field in &fields.named {
        let name = field.ident.as_ref().unwrap();
        let ty = &field.ty;

        let init = crate::block::default_init_for_type(ty);
        new_inits.push(quote!(#name: #init));
        size_terms.push(quote!(::core::mem::size_of::<#ty>()));

        if crate::common::parse_field_skip(&field.attrs, "ct_section")? {
            continue;
        }
        check_block_path(ty)?;
        block_tys.push(ty);
        block_idents.push(name);
        block_aliases.push(format_ident!("__ct_block_of_{}", name));
    }

    let base_exprs: Vec<TokenStream2> = block_idents
        .iter()
        .map(|name| quote!(#struct_ty::BASE + ::core::mem::offset_of!(#struct_ty, #name) as u16))
        .collect();

    let layouts: Vec<TokenStream2> = block_tys
        .iter()
        .map(|ty| quote!(<#ty as ::control_table::__private::BlockLayout>))
        .collect();

    let n_writable = quote!(0 #(+ #layouts::WRITABLE.len())*);
    let n_cmp = quote!(0 #(+ #layouts::CMP_RULES.len())*);
    let n_allowed = quote!(0 #(+ #layouts::ALLOWED_RULES.len())*);
    let n_fields = quote!(0 #(+ #layouts::FIELDS.len())*);
    let n_units = quote!(0 #(+ #layouts::UNITS.len())*);

    // Blocks in declaration order, which is address order, so the first
    // failing rule is the one at the lowest address. Only `addr` moves to its
    // table address. A rule's register side is a table address already.
    let rebase_rule = |src: TokenStream2, base_expr: &TokenStream2| {
        crate::common::fill_loop(
            src,
            quote!(let base = #base_expr;),
            quote!(let mut r = src[i]; r.addr += base; out[__n] = r;),
        )
    };
    let cmp_copy: Vec<TokenStream2> = layouts
        .iter()
        .zip(&base_exprs)
        .map(|(l, base_expr)| rebase_rule(quote!(#l::CMP_RULES), base_expr))
        .collect();
    let allowed_copy: Vec<TokenStream2> = layouts
        .iter()
        .zip(&base_exprs)
        .map(|(l, base_expr)| rebase_rule(quote!(#l::ALLOWED_RULES), base_expr))
        .collect();
    let fields_copy: Vec<TokenStream2> = layouts
        .iter()
        .zip(&base_exprs)
        .map(|(l, base_expr)| rebase_rule(quote!(#l::FIELDS), base_expr))
        .collect();
    let writable_copy: Vec<TokenStream2> = layouts
        .iter()
        .zip(&base_exprs)
        .map(|(l, base_expr)| {
            crate::common::fill_loop(
                quote!(#l::WRITABLE),
                quote!(let base = #base_expr;),
                quote!(out[__n] = (src[i].0 + base, src[i].1);),
            )
        })
        .collect();
    let units_copy: Vec<TokenStream2> = layouts
        .iter()
        .zip(&base_exprs)
        .map(|(l, base_expr)| {
            crate::common::fill_loop(
                quote!(#l::UNITS),
                quote!(let base = #base_expr;),
                quote!(out[__n] = (src[i].0 + base, src[i].1, src[i].2);),
            )
        })
        .collect();

    // A block's macro has the block's name, so importing the block type
    // under an alias brings the macro along. The alias lets the field type
    // be any path, and the nested modules reach it through `super`.
    let block_imports: Vec<TokenStream2> = block_tys
        .iter()
        .zip(&block_aliases)
        .map(|(ty, alias)| {
            quote! {
                #[doc(hidden)]
                #[allow(unused_imports, non_camel_case_types)]
                use #ty as #alias;
            }
        })
        .collect();

    let addr_mods: Vec<TokenStream2> = block_idents
        .iter()
        .zip(&block_aliases)
        .map(|(name, alias)| {
            let block_doc = format!("Table addresses of the fields of `{struct_ty}::{name}`.");
            quote! {
                #[doc = #block_doc]
                #[allow(dead_code)]
                pub mod #name {
                    use super::super::{#struct_ty, #alias};
                    #alias!(@addr_consts
                        base = (#struct_ty::BASE
                            + ::core::mem::offset_of!(#struct_ty, #name) as u16),
                        block_ty = #alias);
                }
            }
        })
        .collect();

    let field_mods: Vec<TokenStream2> = block_idents
        .iter()
        .zip(&block_aliases)
        .map(|(name, alias)| {
            let block_doc = format!("Field tokens of the fields of `{struct_ty}::{name}`.");
            quote! {
                #[doc = #block_doc]
                #[allow(dead_code)]
                pub mod #name {
                    use super::super::{#struct_ty, #alias};
                    #alias!(@field_consts
                        base = (#struct_ty::BASE
                            + ::core::mem::offset_of!(#struct_ty, #name) as u16),
                        block_ty = #alias,
                        section_ty = #struct_ty);
                }
            }
        })
        .collect();

    let addr_mod_doc = format!("Table addresses of the fields in `{struct_ty}`.");
    let field_mod_doc = format!("Field tokens of the fields in `{struct_ty}`.");
    let dispatch_calls: Vec<TokenStream2> = block_idents
        .iter()
        .zip(&base_exprs)
        .map(|(name, base_expr)| {
            quote! {
                self.#name.dispatch_events(abs_addr, len, #base_expr, hooks);
            }
        })
        .collect();

    let shared_calls: Vec<TokenStream2> = block_idents
        .iter()
        .zip(&block_tys)
        .zip(&base_exprs)
        .map(|((name, ty), base_expr)| {
            quote! {
                // SAFETY: `p` points to this section in a cell, so the field
                // pointer points to the block inside it.
                unsafe {
                    <#ty>::ct_dispatch_shared(&raw mut (*p).#name, abs_addr, len, #base_expr, hooks);
                }
            }
        })
        .collect();

    let where_clause = crate::common::hooks_where_clause(&hooks_bound);
    let dispatch_args = if dispatch_calls.is_empty() {
        quote!(_abs_addr: u16, _len: u16, _hooks: &mut H)
    } else {
        quote!(abs_addr: u16, len: u16, hooks: &mut H)
    };
    let shared_args = if dispatch_calls.is_empty() {
        quote!(_p: *mut Self, #dispatch_args)
    } else {
        quote!(p: *mut Self, #dispatch_args)
    };

    Ok(quote! {
        impl #struct_ty {
            /// Address of the section's first byte.
            pub const BASE: u16 = #base;
            /// Size of the section in bytes.
            pub const SIZE: u16 = #size;
        }

        // SAFETY: every list is the blocks' own, moved to each block's place
        // in this section.
        unsafe impl ::control_table::__private::SectionLayout for #struct_ty {
            const BASE: u16 = #base;
            const SIZE: u16 = #size;

            const WRITABLE: &'static [(u16, u16)] = &{
                let mut out = [(0u16, 0u16); #n_writable];
                let mut __n = 0;
                #(#writable_copy)*
                out
            };

            const CMP_RULES: &'static [::control_table::__private::CmpRule] = &{
                let mut out =
                    [::control_table::__private::CmpRule { addr: 0, spec: 0, val: 0 }; #n_cmp];
                let mut __n = 0;
                #(#cmp_copy)*
                out
            };

            const ALLOWED_RULES: &'static [::control_table::__private::AllowedRule] = &{
                let mut out =
                    [::control_table::__private::AllowedRule { addr: 0, allowed: &[] }; #n_allowed];
                let mut __n = 0;
                #(#allowed_copy)*
                out
            };

            const FIELDS: &'static [::control_table::descriptor::FieldDesc] = &{
                let mut out = [::control_table::descriptor::FieldDesc::EMPTY; #n_fields];
                let mut __n = 0;
                #(#fields_copy)*
                out
            };

            const UNITS: &'static [(u16, u16, u16)] = &{
                let mut out = [(0u16, 0u16, 0u16); #n_units];
                let mut __n = 0;
                #(#units_copy)*
                out
            };
        }

        #[allow(clippy::new_without_default)]
        impl #struct_ty {
            /// Returns the section with every block at its starting value.
            pub const fn new() -> Self {
                Self { #(#new_inits),* }
            }
        }

        impl #struct_ty {
            /// Calls the hook of every hooked field that overlaps
            /// `[abs_addr, abs_addr + len)`.
            pub fn dispatch_events<H>(
                &self,
                #dispatch_args,
            ) #where_clause {
                #(#dispatch_calls)*
            }

            /// `dispatch_events` through a pointer into a shared cell, with
            /// no reference to the section.
            ///
            /// # Safety
            ///
            /// `p` points to this section inside a table cell.
            #[doc(hidden)]
            pub unsafe fn ct_dispatch_shared<H>(
                #shared_args,
            ) #where_clause {
                #(#shared_calls)*
            }
        }

        #(#block_imports)*

        #[doc = #addr_mod_doc]
        pub mod addr {
            #(#addr_mods)*
        }

        #[doc = #field_mod_doc]
        pub mod field {
            #(#field_mods)*
        }

        const _: () = {
            assert!(
                ::core::mem::size_of::<#struct_ty>() == (#size as usize),
                "Section struct size does not equal its `size`. Add a `#[ct_section(skip)]` tail array to fill it.",
            );
            assert!(
                0 #(+ #size_terms)* == ::core::mem::size_of::<#struct_ty>(),
                "Section struct has repr(C) padding. Add a `#[ct_section(skip)]` array where the gap is, so every byte of the register map is initialized.",
            );
        };
    })
}

fn parse_section_attrs(attrs: &[Attribute]) -> syn::Result<SectionAttrs> {
    let mut out = SectionAttrs::default();
    for attr in attrs {
        if !attr.path().is_ident("ct_section") {
            continue;
        }
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("base") {
                out.base = Some(m.value()?.parse()?);
                Ok(())
            } else if m.path.is_ident("size") {
                out.size = Some(m.value()?.parse()?);
                Ok(())
            } else if m.path.is_ident("hooks") {
                out.hooks = Some(m.value()?.parse()?);
                Ok(())
            } else {
                Err(m.error("unknown ct_section key (expected base|size|hooks)"))
            }
        })?;
    }
    Ok(out)
}

/// A block field's type is a plain path: the section imports it with `use`.
fn check_block_path(ty: &Type) -> syn::Result<()> {
    let plain = match ty {
        Type::Path(TypePath { qself: None, path }) => {
            path.segments.iter().all(|s| s.arguments.is_none())
        }
        _ => false,
    };
    if plain {
        Ok(())
    } else {
        Err(syn::Error::new(
            ty.span(),
            "A section field's type must be a plain path to a `#[derive(Block)]` struct, like \
             `Limits` or `blocks::Limits`.",
        ))
    }
}

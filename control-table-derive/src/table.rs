use proc_macro2::TokenStream as TokenStream2;
use quote::{format_ident, quote};
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Expr, Fields, Ident, Type};

#[derive(Default)]
struct TableAttrs {
    size: Option<Expr>,
}

pub fn expand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let table_ty = &input.ident;

    crate::common::check_repr(&input.attrs, table_ty.span(), "Table")?;

    let Data::Struct(s) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "Table can only be derived for structs",
        ));
    };
    let Fields::Named(fields) = &s.fields else {
        return Err(syn::Error::new(
            input.span(),
            "Table requires a struct with named fields",
        ));
    };

    let attrs = parse_table_attrs(&input.attrs)?;
    let size = attrs.size.ok_or_else(|| {
        syn::Error::new(table_ty.span(), "Table requires `#[ct_table(size = ...)]`")
    })?;

    let mut size_terms: Vec<TokenStream2> = Vec::new();
    let mut new_inits: Vec<TokenStream2> = Vec::new();

    let mut sec_tys: Vec<&Type> = Vec::new();
    let mut sec_idents: Vec<&Ident> = Vec::new();

    for field in &fields.named {
        let name = field.ident.as_ref().unwrap();
        let ty = &field.ty;

        let init = crate::block::default_init_for_type(ty);
        new_inits.push(quote!(#name: #init));
        size_terms.push(quote!(::core::mem::size_of::<#ty>()));

        if crate::common::parse_field_skip(&field.attrs, "ct_table")? {
            crate::block::check_reserved(ty)?;
            continue;
        }
        sec_tys.push(ty);
        sec_idents.push(name);
    }

    let words = quote!((#size as usize).div_ceil(32));
    let layouts: Vec<TokenStream2> = sec_tys
        .iter()
        .map(|ty| quote!(<#ty as ::control_table::__private::SectionLayout>))
        .collect();

    let writable_fill: Vec<TokenStream2> = layouts
        .iter()
        .map(|l| {
            quote! {
                {
                    let spans = #l::WRITABLE;
                    let mut si = 0;
                    while si < spans.len() {
                        let (off, len) = spans[si];
                        let mut b = off as usize;
                        let end = off as usize + len as usize;
                        while b < end {
                            w[b / 32] |= 1u32 << (b % 32);
                            b += 1;
                        }
                        si += 1;
                    }
                }
            }
        })
        .collect();

    let unit_fill: Vec<TokenStream2> = layouts
        .iter()
        .map(|l| {
            quote! {
                {
                    let units = #l::UNITS;
                    let mut si = 0;
                    while si < units.len() {
                        let (off, len, unit) = units[si];
                        let mut k = 1;
                        while k < len as usize {
                            if k % unit as usize != 0 {
                                let b = off as usize + k;
                                w[b / 32] &= !(1u32 << (b % 32));
                            }
                            k += 1;
                        }
                        si += 1;
                    }
                }
            }
        })
        .collect();

    let chunks = quote!((#size as usize).div_ceil(::control_table::__private::RULE_CHUNK));

    let n_cmp = quote!(0 #(+ #layouts::CMP_RULES.len())*);
    let n_allowed = quote!(0 #(+ #layouts::ALLOWED_RULES.len())*);
    let n_fields = quote!(0 #(+ #layouts::FIELDS.len())*);

    let cmp_fill: Vec<TokenStream2> = layouts
        .iter()
        .map(|l| {
            crate::common::fill_loop(quote!(#l::CMP_RULES), quote!(), quote!(out[__n] = src[i];))
        })
        .collect();

    let allowed_fill: Vec<TokenStream2> = layouts
        .iter()
        .map(|l| {
            crate::common::fill_loop(
                quote!(#l::ALLOWED_RULES),
                quote!(),
                quote!(out[__n] = src[i];),
            )
        })
        .collect();

    let fields_fill: Vec<TokenStream2> = layouts
        .iter()
        .map(|l| crate::common::fill_loop(quote!(#l::FIELDS), quote!(), quote!(out[__n] = src[i];)))
        .collect();

    let run_hooks = quote!(::control_table::__private::RunHooks<H>);
    let hook_calls: Vec<TokenStream2> = sec_idents
        .iter()
        .zip(&sec_tys)
        .map(|(name, ty)| quote!(<#ty as #run_hooks>::run_hooks(&self.#name, addr, len, 0, hooks);))
        .collect();

    let addr_reexports: Vec<TokenStream2> = sec_idents
        .iter()
        .map(|name| quote!(pub use super::#name::addr as #name;))
        .collect();

    let field_reexports: Vec<TokenStream2> = sec_idents
        .iter()
        .map(|name| quote!(pub use super::#name::field as #name;))
        .collect();

    let shared_hook_calls: Vec<TokenStream2> = sec_idents
        .iter()
        .zip(&sec_tys)
        .map(|(name, ty)| {
            quote! {
                // SAFETY: the pointer comes from the cell and points to the
                // section inside it.
                unsafe {
                    <#ty as #run_hooks>::run_hooks_shared(
                        &raw mut (*p).#name, addr, len, 0, hooks,
                    );
                }
            }
        })
        .collect();

    let base_offset_asserts: Vec<TokenStream2> = sec_idents
        .iter()
        .zip(&layouts)
        .map(|(name, l)| {
            quote! {
                assert!(
                    ::core::mem::offset_of!(#table_ty, #name) as u16 == #l::BASE,
                    "section base must equal its byte offset in the table",
                );
            }
        })
        .collect();

    let extents: Vec<TokenStream2> = layouts
        .iter()
        .map(|l| quote!((#l::BASE, #l::SIZE)))
        .collect();

    let hook_args = if sec_idents.is_empty() {
        quote!(_addr: u16, _len: u16, _hooks: &mut H)
    } else {
        quote!(addr: u16, len: u16, hooks: &mut H)
    };

    // Orphan rules forbid `impl RegisterMap for UnsafeCell<#table_ty>` in the
    // consumer crate (foreign trait, non-fundamental foreign wrapper). A local
    // #[repr(transparent)] newtype is orphan-legal, and its interior UnsafeCell
    // keeps `base()`'s pointer mutably-provenanced (writes through a `&#table_ty`
    // would be UB).
    let cell_ty = format_ident!("{table_ty}Cell");
    let cell_doc = format!(
        "Holds a `{table_ty}` that several contexts share without a lock, for \
         example in a `static`. Read and write fields with `get` and `set` and \
         a token from `field`, or bytes by address through \
         `control_table::RegisterFile`. No `&self` method hands out a reference into the \
         table."
    );
    let cell_new_doc = format!("Returns a cell holding `{table_ty}::new()`.");
    let addr_mod_doc = format!("Table addresses of the fields in `{table_ty}`, by section.");
    let field_mod_doc = format!("Field tokens of the fields in `{table_ty}`, by section.");
    let shared_hook_p = if shared_hook_calls.is_empty() {
        quote!()
    } else {
        quote!(let p = self.0.get();)
    };

    Ok(quote! {
        impl #table_ty {
            /// The descriptor of every field that is not skipped, in address
            /// order, with table addresses.
            pub const FIELDS: &'static [::control_table::descriptor::FieldDesc] =
                <#cell_ty as ::control_table::RegisterMap>::FIELDS;
        }

        #[allow(clippy::new_without_default)]
        impl #table_ty {
            /// Returns the table with every field at its starting value.
            pub const fn new() -> Self {
                Self { #(#new_inits),* }
            }

            /// Returns the table's bytes, the register map a host sees.
            pub fn as_bytes(&self) -> &[u8; (#size) as usize] {
                // SAFETY: the table is `size` bytes with no padding (asserted
                // below), so every byte is initialized.
                unsafe { &*(self as *const Self).cast::<[u8; (#size) as usize]>() }
            }

            /// Returns the table as a shared cell for as long as the exclusive
            /// borrow lasts, for the byte methods of
            /// `control_table::RegisterFile`.
            pub fn share(&mut self) -> &#cell_ty {
                // SAFETY: the cell is `repr(transparent)` over
                // `UnsafeCell<Self>`, which has the layout of `Self`, and the
                // exclusive borrow leaves the cell the only way in.
                unsafe { &*(self as *mut Self as *const #cell_ty) }
            }
        }

        #[doc = #cell_doc]
        #[repr(transparent)]
        pub struct #cell_ty(::core::cell::UnsafeCell<#table_ty>);

        // SAFETY: every safe method moves fields with atomic loads and stores
        // and hands out no reference into the table.
        unsafe impl ::core::marker::Sync for #cell_ty where #table_ty: ::core::marker::Send {}

        #[allow(clippy::new_without_default)]
        impl #cell_ty {
            #[doc = #cell_new_doc]
            pub const fn new() -> Self {
                Self(::core::cell::UnsafeCell::new(#table_ty::new()))
            }

            /// Returns a cell holding `table`.
            pub const fn from_table(table: #table_ty) -> Self {
                Self(::core::cell::UnsafeCell::new(table))
            }

            /// Returns the table through the exclusive borrow.
            pub fn get_mut(&mut self) -> &mut #table_ty {
                self.0.get_mut()
            }

            /// Returns the table.
            pub fn into_inner(self) -> #table_ty {
                self.0.into_inner()
            }

            /// Loads the field `field` names, with one load.
            ///
            /// For a field marked `#[ct_field(as = Type)]` it converts the
            /// integer to `Type` with `From`.
            #[inline(always)]
            pub fn get<__S, __T, __R>(
                &self,
                field: ::control_table::Field<__S, __T, __R>,
            ) -> __T
            where
                __S: ::control_table::SectionOf<#table_ty>,
                __R: ::control_table::Scalar,
                __T: ::core::convert::From<__R>,
            {
                // SAFETY: the `SectionOf<Table>` bound puts the token's field
                // inside this table, aligned for its type `__R`.
                __T::from(unsafe {
                    ::control_table::__private::load_field(
                        self.0.get().cast::<u8>().add(field.addr() as usize).cast::<__R>(),
                    )
                })
            }

            /// Stores `value` in the field `field` names, with one store. It
            /// runs none of the host's checks.
            ///
            /// For a field marked `#[ct_field(as = Type)]` it converts `value`
            /// to the field's integer with `From`.
            #[inline(always)]
            pub fn set<__S, __T, __R>(
                &self,
                field: ::control_table::Field<__S, __T, __R>,
                value: __T,
            ) where
                __S: ::control_table::SectionOf<#table_ty>,
                __R: ::control_table::Scalar + ::core::convert::From<__T>,
            {
                // SAFETY: as `get`.
                unsafe {
                    ::control_table::__private::store_field(
                        self.0.get().cast::<u8>().add(field.addr() as usize).cast::<__R>(),
                        __R::from(value),
                    )
                }
            }

            /// Loads elements of the array field `field` names into `dst`,
            /// from element `first` on, with one load per element in address
            /// order. Returns the count loaded, `dst.len()` capped at the
            /// elements from `first` to the end, or 0 when `first` is past
            /// the end.
            ///
            /// Each element is loaded as `get` loads it.
            #[inline(always)]
            pub fn get_elems<__S, __T, __R, const __N: usize>(
                &self,
                field: ::control_table::Field<__S, [__T; __N], [__R; __N]>,
                first: usize,
                dst: &mut [__T],
            ) -> usize
            where
                __S: ::control_table::SectionOf<#table_ty>,
                __R: ::control_table::Scalar,
                __T: ::core::convert::From<__R>,
            {
                // SAFETY: as `get`, for the whole `[__R; __N]`.
                unsafe {
                    ::control_table::__private::load_elems(
                        self.0.get().cast::<u8>().add(field.addr() as usize).cast::<__R>(),
                        __N,
                        first,
                        dst,
                    )
                }
            }

            /// Stores `src` in the elements of the array field `field` names,
            /// from element `first` on, with one store per element in address
            /// order. Returns the count stored, capped as in `get_elems`. It
            /// runs none of the host's checks.
            ///
            /// Each element is stored as `set` stores it.
            #[inline(always)]
            pub fn set_elems<__S, __T, __R, const __N: usize>(
                &self,
                field: ::control_table::Field<__S, [__T; __N], [__R; __N]>,
                first: usize,
                src: &[__T],
            ) -> usize
            where
                __S: ::control_table::SectionOf<#table_ty>,
                __T: ::core::marker::Copy,
                __R: ::control_table::Scalar + ::core::convert::From<__T>,
            {
                // SAFETY: as `get_elems`.
                unsafe {
                    ::control_table::__private::store_elems(
                        self.0.get().cast::<u8>().add(field.addr() as usize).cast::<__R>(),
                        __N,
                        first,
                        src,
                    )
                }
            }

            /// Returns a pointer to the table, for DMA or raw access.
            ///
            /// Access through it is `unsafe`. The caller makes a reference only
            /// while no other context can touch the table, stores only valid
            /// values in `bool` and enum fields, and loads or stores a field
            /// that another context can access with one access of the field's
            /// width.
            pub fn as_ptr(&self) -> *mut #table_ty {
                self.0.get()
            }

            /// Calls the hook of every hooked field that overlaps
            /// `[addr, addr + len)`, with the field's current value, loaded
            /// one unit at a time. Call it after a write or a commit with the
            /// span written.
            ///
            /// `hooks` implements every hook trait that a block in the table
            /// names.
            #[allow(private_bounds)]
            pub fn run_hooks<H: ?Sized>(&self, #hook_args)
            where
                #(#sec_tys: #run_hooks,)*
            {
                #shared_hook_p
                #(#shared_hook_calls)*
            }
        }

        #(
            // SAFETY: the base asserts below put the section at its `BASE`.
            unsafe impl ::control_table::SectionOf<#table_ty> for #sec_tys {}
        )*

        // SAFETY: `base` is the cell's `UnsafeCell` pointer to the `size`-byte
        // table, and every constant is built from the sections' layouts.
        unsafe impl ::control_table::RegisterMap for #cell_ty {
            const SIZE: usize = #size as usize;

            const WRITABLE: &'static [u32] = &{
                let mut w = [0u32; #words];
                #(#writable_fill)*
                w
            };

            const CMP_RULES: &'static [::control_table::__private::CmpRule] = &{
                let mut out =
                    [::control_table::__private::CmpRule { addr: 0, spec: 0, val: 0 }; #n_cmp];
                let mut __n = 0;
                #(#cmp_fill)*
                out
            };

            const ALLOWED_RULES: &'static [::control_table::__private::AllowedRule] = &{
                let mut out =
                    [::control_table::__private::AllowedRule { addr: 0, allowed: &[] }; #n_allowed];
                let mut __n = 0;
                #(#allowed_fill)*
                out
            };

            const FIELDS: &'static [::control_table::descriptor::FieldDesc] = &{
                let mut out = [::control_table::descriptor::FieldDesc::EMPTY; #n_fields];
                let mut __n = 0;
                #(#fields_fill)*
                out
            };

            const CMP_FROM: &'static [u8] =
                &::control_table::__private::cmp_from::<{ #chunks }>(Self::CMP_RULES);

            const ALLOWED_FROM: &'static [u8] =
                &::control_table::__private::allowed_from::<{ #chunks }>(Self::ALLOWED_RULES);

            const UNIT_START: &'static [u32] = &{
                let mut w = [!0u32; #words];
                #(#unit_fill)*
                w
            };

            fn base(&self) -> *mut u8 {
                self.0.get() as *mut u8
            }
        }

        impl #table_ty {
            /// Calls the hook of every hooked field that overlaps
            /// `[addr, addr + len)`, with the field's current value. Call it
            /// after a write or a commit with the span written.
            ///
            /// `hooks` implements every hook trait that a block in the table
            /// names.
            #[allow(private_bounds)]
            pub fn run_hooks<H: ?Sized>(&self, #hook_args)
            where
                #(#sec_tys: #run_hooks,)*
            {
                #(#hook_calls)*
            }
        }

        #[doc = #addr_mod_doc]
        pub mod addr {
            #(#addr_reexports)*
        }

        #[doc = #field_mod_doc]
        pub mod field {
            #(#field_reexports)*
        }

        const _: () = {
            assert!(
                ::core::mem::align_of::<::core::sync::atomic::AtomicU16>()
                    == ::core::mem::align_of::<u16>()
                    && ::core::mem::align_of::<::core::sync::atomic::AtomicU32>()
                        == ::core::mem::align_of::<u32>(),
                "the shared cell needs AtomicU16 and AtomicU32 aligned like u16 and u32 on this target",
            );
            assert!(
                ::core::mem::size_of::<#table_ty>() == (#size as usize),
                "Table struct size does not equal its `size`. Add a `#[ct_table(skip)]` tail array to fill it.",
            );
            assert!(
                0 #(+ #size_terms)* == ::core::mem::size_of::<#table_ty>(),
                "Table struct has repr(C) padding. Add a `#[ct_table(skip)]` array where the gap is, so every byte of the register map is initialized.",
            );

            #(#base_offset_asserts)*

            ::control_table::__private::assert_rule_units(
                <#cell_ty as ::control_table::RegisterMap>::CMP_RULES,
                <#cell_ty as ::control_table::RegisterMap>::UNIT_START,
            );

            const EXTENTS: &[(u16, u16)] = &[#(#extents),*];
            let mut i = 0;
            while i < EXTENTS.len() {
                let (ai, si) = EXTENTS[i];
                assert!(
                    (ai as u32) + (si as u32) <= (#size as u32),
                    "section extends past the table end",
                );
                let mut j = i + 1;
                while j < EXTENTS.len() {
                    let (aj, sj) = EXTENTS[j];
                    let i_end = (ai as u32) + (si as u32);
                    let j_end = (aj as u32) + (sj as u32);
                    assert!(
                        (ai as u32) >= j_end || (aj as u32) >= i_end,
                        "sections overlap within the table",
                    );
                    j += 1;
                }
                i += 1;
            }
        };
    })
}

fn parse_table_attrs(attrs: &[Attribute]) -> syn::Result<TableAttrs> {
    let mut out = TableAttrs::default();
    for attr in attrs {
        if !attr.path().is_ident("ct_table") {
            continue;
        }
        if matches!(attr.meta, syn::Meta::Path(_)) {
            continue;
        }
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("size") {
                out.size = Some(m.value()?.parse()?);
                Ok(())
            } else {
                Err(m.error("unknown ct_table key (expected `size`)"))
            }
        })?;
    }
    Ok(out)
}

use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::token::PathSep;
use syn::{Attribute, Data, DeriveInput, Expr, Fields, Ident, Path, PathSegment, Type};

#[derive(Copy, Clone)]
enum AccessMode {
    Ro,
    Rw,
}

#[derive(Copy, Clone)]
enum CmpOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Bits,
    MaxOnes,
    /// `within = (lo, hi)`: the expr is that two-element tuple.
    Within,
}

impl CmpOp {
    /// The matching `control_table::rules::OP_*` const, as a path token.
    fn const_tokens(self) -> TokenStream2 {
        match self {
            CmpOp::Lt => quote!(::control_table::__private::OP_LT),
            CmpOp::Le => quote!(::control_table::__private::OP_LE),
            CmpOp::Gt => quote!(::control_table::__private::OP_GT),
            CmpOp::Ge => quote!(::control_table::__private::OP_GE),
            CmpOp::Eq => quote!(::control_table::__private::OP_EQ),
            CmpOp::Ne => quote!(::control_table::__private::OP_NE),
            CmpOp::Bits => quote!(::control_table::__private::OP_BITS),
            CmpOp::MaxOnes => quote!(::control_table::__private::OP_MAX_ONES),
            CmpOp::Within => quote!(::control_table::__private::OP_IN),
        }
    }
}

struct FieldAttrs {
    skip: bool,
    access: AccessMode,
    compares: Vec<(CmpOp, Expr)>,
    abs: bool,
    /// Every compare also passes while the field and its pair partner
    /// (`rules::SPEC_OFF_PAIR`) both read 0.
    off_pair: bool,
    hook: Option<Path>,
    /// `as = Type`: `get` and `set` take and return `Type` for this integer
    /// field.
    as_ty: Option<Type>,
}

impl Default for FieldAttrs {
    fn default() -> Self {
        Self {
            skip: false,
            access: AccessMode::Rw,
            compares: Vec::new(),
            abs: false,
            off_pair: false,
            hook: None,
            as_ty: None,
        }
    }
}

struct HookBinding<'a> {
    field_ident: &'a Ident,
    field_ty: &'a Type,
    trait_path: Path,
    method_ident: Ident,
}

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
                ::control_table::__private::unit_width::<#ty>() as u16,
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
        field_descs.push(quote! {
            ::control_table::descriptor::FieldDesc {
                name: #name_str,
                addr: #rel_addr,
                width: ::core::mem::size_of::<#ty>() as u16,
                writable: #writable_flag,
                kind: #kind,
                min: #min,
                max: #max,
            }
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

fn build_hooks_emit(struct_ty: &Ident, bindings: &[HookBinding<'_>]) -> TokenStream2 {
    let unique_traits = unique_trait_paths(bindings);
    // The span test of one hooked field, and the call with its value.
    let call = |b: &HookBinding<'_>, value: TokenStream2| {
        let field_ident = b.field_ident;
        let field_ty = b.field_ty;
        let trait_path = &b.trait_path;
        let method_ident = &b.method_ident;
        quote! {
            {
                let __f_lo = base as u32
                    + ::core::mem::offset_of!(#struct_ty, #field_ident) as u32;
                let __f_hi = __f_lo + ::core::mem::size_of::<#field_ty>() as u32;
                let __w_lo = addr as u32;
                let __w_hi = __w_lo + len as u32;
                if __w_lo < __f_hi && __f_lo < __w_hi {
                    <H as #trait_path>::#method_ident(hooks, #value);
                }
            }
        }
    };
    let body: Vec<TokenStream2> = bindings
        .iter()
        .map(|b| {
            let field_ident = b.field_ident;
            call(b, quote!(self.#field_ident))
        })
        .collect();
    let shared_body: Vec<TokenStream2> = bindings
        .iter()
        .map(|b| {
            let field_ident = b.field_ident;
            call(
                b,
                // SAFETY: the caller's `p` points to this block in a cell.
                // The field is loaded one unit at a time.
                quote!(unsafe {
                    ::control_table::__private::load_field(&raw mut (*p).#field_ident)
                }),
            )
        })
        .collect();

    let args = if bindings.is_empty() {
        quote!(_addr: u16, _len: u16, _base: u16, _hooks: &mut H)
    } else {
        quote!(addr: u16, len: u16, base: u16, hooks: &mut H)
    };
    let p = if bindings.is_empty() {
        quote!(_p)
    } else {
        quote!(p)
    };

    quote! {
        impl<H: ?Sized #(+ #unique_traits)*> ::control_table::__private::RunHooks<H>
            for #struct_ty
        {
            fn run_hooks(&self, #args) {
                #(#body)*
            }

            unsafe fn run_hooks_shared(#p: *mut Self, #args) {
                #(#shared_body)*
            }
        }
    }
}

fn unique_trait_paths<'a>(bindings: &'a [HookBinding<'_>]) -> Vec<&'a Path> {
    let mut out: Vec<&Path> = Vec::new();
    for b in bindings {
        if !out.iter().any(|p| path_eq(p, &b.trait_path)) {
            out.push(&b.trait_path);
        }
    }
    out
}

fn path_eq(a: &Path, b: &Path) -> bool {
    use quote::ToTokens;
    a.to_token_stream().to_string() == b.to_token_stream().to_string()
}

/// Splits `Trait::method` into (Trait, method). If `hook` is a single ident
/// and the block declared `#[ct_block(hooks = ...)]`, that trait is used as
/// the prefix.
fn resolve_hook_path(hook: &Path, block_trait: Option<&Path>) -> syn::Result<(Path, Ident)> {
    let total = hook.segments.len();
    if total >= 2 {
        let mut trait_path = Path {
            leading_colon: hook.leading_colon,
            segments: Punctuated::<PathSegment, PathSep>::new(),
        };
        for (i, seg) in hook.segments.iter().enumerate() {
            if i == total - 1 {
                break;
            }
            trait_path.segments.push(seg.clone());
        }
        let method_ident = hook.segments.last().unwrap().ident.clone();
        Ok((trait_path, method_ident))
    } else {
        let method_ident = hook
            .segments
            .last()
            .map(|s| s.ident.clone())
            .ok_or_else(|| syn::Error::new(hook.span(), "empty hook path"))?;
        let trait_path = block_trait.ok_or_else(|| {
            syn::Error::new(
                hook.span(),
                "single-ident `hook = name` requires `#[ct_block(hooks = TraitPath)]` on the block",
            )
        })?;
        Ok((trait_path.clone(), method_ident))
    }
}

fn parse_block_attrs(attrs: &[Attribute]) -> syn::Result<Option<Path>> {
    let mut hooks_trait = None;
    for attr in attrs {
        if !attr.path().is_ident("ct_block") {
            continue;
        }
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("hooks") {
                hooks_trait = Some(m.value()?.parse()?);
                Ok(())
            } else if m.path.is_ident("validators") {
                Err(m.error("block validators are gone in Block; move the check to a field rule"))
            } else {
                Err(m.error("unknown ct_block key (expected `hooks = TraitPath`)"))
            }
        })?;
    }
    Ok(hooks_trait)
}

fn parse_field_attrs(attrs: &[Attribute]) -> syn::Result<FieldAttrs> {
    let mut out = FieldAttrs::default();
    for attr in attrs {
        if !attr.path().is_ident("ct_field") {
            continue;
        }
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("skip") {
                out.skip = true;
                Ok(())
            } else if m.path.is_ident("abs") {
                out.abs = true;
                Ok(())
            } else if m.path.is_ident("off_pair") {
                out.off_pair = true;
                Ok(())
            } else if m.path.is_ident("access") {
                let val = m.value()?;
                let ident: Ident = val.parse()?;
                out.access = match ident.to_string().as_str() {
                    "ro" => AccessMode::Ro,
                    "rw" => AccessMode::Rw,
                    "reserved" => {
                        return Err(syn::Error::new(
                            ident.span(),
                            "`access = reserved` is gone; use `skip` for padding fields",
                        ));
                    }
                    other => {
                        return Err(syn::Error::new(
                            ident.span(),
                            format!("unknown access `{other}` (expected ro|rw)"),
                        ));
                    }
                };
                Ok(())
            } else if m.path.is_ident("as") {
                out.as_ty = Some(m.value()?.parse()?);
                Ok(())
            } else if m.path.is_ident("hook") {
                let val = m.value()?;
                out.hook = Some(val.parse()?);
                Ok(())
            } else if let Some(op) = cmp_op_for_path(&m.path) {
                let val = m.value()?;
                let expr: Expr = val.parse()?;
                if let CmpOp::Within = op {
                    within_pair(&expr)?;
                }
                out.compares.push((op, expr));
                Ok(())
            } else {
                Err(m.error("unknown ct_field key"))
            }
        })?;
    }
    Ok(out)
}

fn cmp_op_for_path(path: &Path) -> Option<CmpOp> {
    let ident = path.get_ident()?;
    Some(match ident.to_string().as_str() {
        "lt" => CmpOp::Lt,
        "le" => CmpOp::Le,
        "gt" => CmpOp::Gt,
        "ge" => CmpOp::Ge,
        "eq" => CmpOp::Eq,
        "ne" => CmpOp::Ne,
        "bits" => CmpOp::Bits,
        "max_ones" => CmpOp::MaxOnes,
        "within" => CmpOp::Within,
        _ => return None,
    })
}

/// Allowed-byte rule source and rule count, from an array's innermost element
/// type: `bool` -> `BOOL_ALLOWED`, one rule per byte; any other non-primitive
/// path type -> `<Ty as TypeRules>::ALLOWED`, one rule per byte when it is
/// `Some` (an enum) and none when it is `None` (a flags type); primitives ->
/// none.
fn auto_enum_allowed(ty: &Type) -> Option<(TokenStream2, Option<TokenStream2>)> {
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
fn innermost(ty: &Type) -> &Type {
    match ty {
        Type::Array(arr) => innermost(&arr.elem),
        Type::Group(g) => innermost(&g.elem),
        Type::Paren(p) => innermost(&p.elem),
        _ => ty,
    }
}

/// The innermost element type when it is neither a primitive nor `bool`:
/// an `Enum` or `Flags` type, dispatched through `TypeRules`.
fn non_primitive_elem(ty: &Type) -> Option<&Type> {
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
fn non_primitive_scalar(ty: &Type) -> Option<&Type> {
    match ungroup(ty) {
        Type::Array(_) => None,
        _ => non_primitive_elem(ty),
    }
}

/// `ty` without the groups and parentheses a `macro_rules` `$t:ty` adds.
fn ungroup(ty: &Type) -> &Type {
    match ty {
        Type::Group(g) => ungroup(&g.elem),
        Type::Paren(p) => ungroup(&p.elem),
        _ => ty,
    }
}

/// The integer element type of an `as = Type` field.
fn int_elem(ty: &Type) -> Option<&Type> {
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
fn as_shape(ty: &Type, as_ty: &Type) -> TokenStream2 {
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
fn field_init_for_type(ty: &Type) -> TokenStream2 {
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
const PRIMITIVE_INTS: &[&str] = &[
    "u8", "u16", "u32", "u64", "u128", "i8", "i16", "i32", "i64", "i128",
];

fn is_primitive(name: &str) -> bool {
    PRIMITIVE_INTS.contains(&name) || matches!(name, "f32" | "f64")
}

/// A primitive, `bool`, or an array of them with a literal length: a type
/// that means the same in any module. A length that names a constant does
/// not, so such an array is spelled through `FieldType`.
fn is_primitive_type(ty: &Type) -> bool {
    match ty {
        Type::Array(arr) => matches!(&arr.len, syn::Expr::Lit(_)) && is_primitive_type(&arr.elem),
        Type::Path(tp) => tp
            .path
            .get_ident()
            .is_some_and(|i| is_primitive(&i.to_string()) || i == "bool"),
        _ => false,
    }
}

/// `(width, signed)` for a Cmp rule; errors on u32/arrays/other (no wider Cmp).
fn cmp_width_signed(ty: &Type) -> syn::Result<(u8, bool)> {
    if let Type::Path(tp) = ty
        && let Some(ident) = tp.path.get_ident()
    {
        match ident.to_string().as_str() {
            "u8" => return Ok((1, false)),
            "i8" => return Ok((1, true)),
            "u16" => return Ok((2, false)),
            "i16" => return Ok((2, true)),
            "i32" => return Ok((4, true)),
            _ => {}
        }
    }
    Err(syn::Error::new(
        ty.span(),
        "compare clauses require a primitive integer (u8/u16/i8/i16/i32)",
    ))
}

/// Descriptor `kind` token for a field type, mirroring the runtime helpers:
/// `bool` -> Bool; unsigned ints -> UInt; signed ints -> Int; floats and
/// arrays -> Bytes (no Float kind, none exist in tables); any other path type
/// -> `<Ty as TypeRules>::KIND`, which is `Enum` or `Flags`.
fn field_kind(ty: &Type) -> TokenStream2 {
    if let Type::Array(_) = ty {
        return quote!(::control_table::descriptor::FieldKind::Bytes);
    }
    if let Type::Path(tp) = ty
        && let Some(ident) = tp.path.get_ident()
    {
        match ident.to_string().as_str() {
            "bool" => return quote!(::control_table::descriptor::FieldKind::Bool),
            "u8" | "u16" | "u32" | "u64" | "u128" => {
                return quote!(::control_table::descriptor::FieldKind::UInt);
            }
            "i8" | "i16" | "i32" | "i64" | "i128" => {
                return quote!(::control_table::descriptor::FieldKind::Int);
            }
            "f32" | "f64" => return quote!(::control_table::descriptor::FieldKind::Bytes),
            _ => {}
        }
    }
    let Type::Path(tp) = ty else {
        return quote!(::control_table::descriptor::FieldKind::Bytes);
    };
    let path = &tp.path;
    quote!(<#path as ::control_table::__private::TypeRules>::KIND)
}

/// Descriptor `(min, max)` tokens from a field's compare clauses. Only
/// immediate right-hand sides contribute: a register RHS names another field,
/// and abs bounds are `|x|` bounds, not plain scalar bounds - both export as
/// `None`. `gt`/`lt` fold to inclusive by +/-1; `eq`/`ne` contribute nothing;
/// `within` counts as its `ge` + `le` pair. Two immediates on the same side
/// of one field is an error, not last-wins.
fn field_bounds(
    name: &Ident,
    compares: &[(CmpOp, Expr)],
    abs: bool,
) -> syn::Result<(TokenStream2, TokenStream2)> {
    let mut min: Option<TokenStream2> = None;
    let mut max: Option<TokenStream2> = None;
    let mut sides: Vec<(CmpOp, &Expr)> = Vec::new();
    for (op, expr) in compares {
        if let CmpOp::Within = op {
            let (lo, hi) = within_pair(expr)?;
            sides.extend([(CmpOp::Ge, lo), (CmpOp::Le, hi)]);
        } else {
            sides.push((*op, expr));
        }
    }
    if !abs {
        for (op, expr) in sides {
            if let Expr::Reference(_) = expr {
                continue;
            }
            let (slot, val) = match op {
                CmpOp::Ge => (&mut min, quote!(Some((#expr) as i32))),
                CmpOp::Gt => (&mut min, quote!(Some(((#expr) as i32) + 1))),
                CmpOp::Le => (&mut max, quote!(Some((#expr) as i32))),
                CmpOp::Lt => (&mut max, quote!(Some(((#expr) as i32) - 1))),
                // bit ops are mask contracts, not scalar bounds
                CmpOp::Eq | CmpOp::Ne | CmpOp::Bits | CmpOp::MaxOnes | CmpOp::Within => continue,
            };
            if slot.is_some() {
                return Err(syn::Error::new(
                    name.span(),
                    "two immediate bounds on the same side of one field",
                ));
            }
            *slot = Some(val);
        }
    }
    Ok((
        min.unwrap_or_else(|| quote!(None)),
        max.unwrap_or_else(|| quote!(None)),
    ))
}

/// `(lo, hi)` of a `within` clause.
fn within_pair(expr: &Expr) -> syn::Result<(&Expr, &Expr)> {
    match expr {
        Expr::Tuple(t) if t.elems.len() == 2 => Ok((&t.elems[0], &t.elems[1])),
        _ => Err(syn::Error::new(
            expr.span(),
            "within takes a `(lo, hi)` pair",
        )),
    }
}

/// RHS of a compare as `(is_reg, val_bits)` for a `CmpRule`: a `&path`
/// reference names another register (its addr const is already table-absolute,
/// widened by the helper to the LHS width+signedness - pinned); any other
/// expression is the immediate's `i32` bits.
fn build_rule_val(expr: &Expr) -> (bool, TokenStream2) {
    if let Expr::Reference(r) = expr {
        let inner = &r.expr;
        (true, quote!((#inner) as u32))
    } else {
        (false, quote!(((#expr) as i32) as u32))
    }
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

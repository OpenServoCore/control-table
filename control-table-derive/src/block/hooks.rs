use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::token::PathSep;
use syn::{Ident, Path, PathSegment, Type};

pub(super) struct HookBinding<'a> {
    pub(super) field_ident: &'a Ident,
    pub(super) field_ty: &'a Type,
    pub(super) trait_path: Path,
    pub(super) method_ident: Ident,
}

pub(super) fn build_hooks_emit(struct_ty: &Ident, bindings: &[HookBinding<'_>]) -> TokenStream2 {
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

pub(super) fn unique_trait_paths<'a>(bindings: &'a [HookBinding<'_>]) -> Vec<&'a Path> {
    let mut out: Vec<&Path> = Vec::new();
    for b in bindings {
        if !out.iter().any(|p| path_eq(p, &b.trait_path)) {
            out.push(&b.trait_path);
        }
    }
    out
}

pub(super) fn path_eq(a: &Path, b: &Path) -> bool {
    use quote::ToTokens;
    a.to_token_stream().to_string() == b.to_token_stream().to_string()
}

/// Splits `Trait::method` into (Trait, method). If `hook` is a single ident
/// and the block declared `#[ct_block(hooks = ...)]`, that trait is used as
/// the prefix.
pub(super) fn resolve_hook_path(
    hook: &Path,
    block_trait: Option<&Path>,
) -> syn::Result<(Path, Ident)> {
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

use super::attrs::CmpOp;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::spanned::Spanned;
use syn::{Expr, Ident, Type};

/// Descriptor `(min, max)` tokens from a field's compare clauses. Only
/// immediate right-hand sides contribute: a register RHS names another field,
/// and abs bounds are `|x|` bounds, not plain scalar bounds - both export as
/// `None`. `gt`/`lt` fold to inclusive by +/-1; `eq`/`ne` contribute nothing;
/// `within` counts as its `ge` + `le` pair. Two immediates on the same side
/// of one field is an error, not last-wins.
pub(super) fn field_bounds(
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
pub(super) fn within_pair(expr: &Expr) -> syn::Result<(&Expr, &Expr)> {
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
pub(super) fn build_rule_val(expr: &Expr) -> (bool, TokenStream2) {
    if let Expr::Reference(r) = expr {
        let inner = &r.expr;
        (true, quote!((#inner) as u32))
    } else {
        (false, quote!(((#expr) as i32) as u32))
    }
}

/// `(width, signed)` for a Cmp rule; errors on u32/arrays/other (no wider Cmp).
pub(super) fn cmp_width_signed(ty: &Type) -> syn::Result<(u8, bool)> {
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

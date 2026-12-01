use super::rules::within_pair;
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{Attribute, Expr, Ident, Path, Type};

#[derive(Copy, Clone)]
pub(super) enum AccessMode {
    Ro,
    Rw,
}

#[derive(Copy, Clone)]
pub(super) enum CmpOp {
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
    pub(super) fn const_tokens(self) -> TokenStream2 {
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

pub(super) struct FieldAttrs {
    pub(super) skip: bool,
    pub(super) access: AccessMode,
    pub(super) compares: Vec<(CmpOp, Expr)>,
    pub(super) abs: bool,
    /// Every compare also passes while the field and its pair partner
    /// (`rules::SPEC_OFF_PAIR`) both read 0.
    pub(super) off_pair: bool,
    pub(super) hook: Option<Path>,
    /// `as = Type`: `get` and `set` take and return `Type` for this integer
    /// field.
    pub(super) as_ty: Option<Type>,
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

pub(super) fn parse_block_attrs(attrs: &[Attribute]) -> syn::Result<Option<Path>> {
    let mut hooks_trait = None;
    for attr in attrs {
        if !attr.path().is_ident("ct_block") {
            continue;
        }
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("hooks") {
                hooks_trait = Some(m.value()?.parse()?);
                Ok(())
            } else {
                Err(m.error("unknown ct_block key (expected `hooks = TraitPath`)"))
            }
        })?;
    }
    Ok(hooks_trait)
}

pub(super) fn parse_field_attrs(attrs: &[Attribute]) -> syn::Result<FieldAttrs> {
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

pub(super) fn cmp_op_for_path(path: &Path) -> Option<CmpOp> {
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

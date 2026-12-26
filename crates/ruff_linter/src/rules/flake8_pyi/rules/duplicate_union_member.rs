use rustc_hash::FxHashSet;
use std::collections::HashSet;

use ruff_macros::{ViolationMetadata, derive_message_formats};
use ruff_python_ast::comparable::ComparableExpr;
use ruff_python_ast::helpers::any_over_expr;
use ruff_python_ast::{
    self as ast, AtomicNodeIndex, Expr, ExprBinOp, ExprNoneLiteral, InterpolatedStringElement,
    Operator, PythonVersion,
};
use ruff_python_semantic::analyze::typing::traverse_union_and_optional;
use ruff_text_size::{Ranged, TextRange, TextSize};

use super::generate_union_fix;
use crate::checkers::ast::{Checker, TypingImporter};
use crate::codes::Category;
use crate::{Applicability, Edit, Fix, FixAvailability, Violation};

/// ## What it does
/// Checks for duplicate union members.
///
/// ## Why is this bad?
/// Duplicate union members are redundant and should be removed.
///
/// ## Example
/// ```python
/// foo: str | str
/// ```
///
/// Use instead:
/// ```python
/// foo: str
/// ```
///
/// ## Fix safety
/// This rule's fix is marked as safe unless the union contains comments.
///
/// For nested union, the fix will flatten type expressions into a single
/// top-level union.
///
/// ## References
/// - [Python documentation: `typing.Union`](https://docs.python.org/3/library/typing.html#typing.Union)
#[derive(ViolationMetadata)]
#[violation_metadata(stable_since = "v0.0.262", category = Category::Correctness)]
pub(crate) struct DuplicateUnionMember {
    duplicate_name: String,
}

impl Violation for DuplicateUnionMember {
    const FIX_AVAILABILITY: FixAvailability = FixAvailability::Sometimes;

    #[derive_message_formats]
    fn message(&self) -> String {
        format!("Duplicate union member `{}`", self.duplicate_name)
    }

    fn fix_title(&self) -> Option<String> {
        Some(format!(
            "Remove duplicate union member `{}`",
            self.duplicate_name
        ))
    }
}

/// PYI016
pub(crate) fn duplicate_union_member<'a>(checker: &Checker, expr: &'a Expr) {
    let mut seen_nodes: HashSet<DuplicateUnionMemberKey<'_>, _> = FxHashSet::default();
    let mut unique_nodes: Vec<&Expr> = Vec::new();
    let mut diagnostics = Vec::new();

    let mut union_type = UnionKind::TypingUnion;
    let mut optional_present = false;
    // Adds a member to `literal_exprs` if it is a `Literal` annotation
    let mut check_for_duplicate_members = |expr: &'a Expr, parent: &'a Expr| {
        if matches!(parent, Expr::BinOp(_)) {
            union_type = UnionKind::PEP604;
        }

        let virtual_expr = if is_optional_type(checker, expr) {
            // If the union member is an `Optional`, add a virtual `None` literal.
            optional_present = true;
            &VIRTUAL_NONE_LITERAL
        } else {
            expr
        };

        // If we've already seen this union member, raise a violation.
        if seen_nodes.insert(DuplicateUnionMemberKey::new(checker, virtual_expr)) {
            unique_nodes.push(virtual_expr);
        } else {
            diagnostics.push(checker.report_diagnostic(
                DuplicateUnionMember {
                    duplicate_name: union_member_display(checker, virtual_expr),
                },
                // Use the real expression's range for diagnostics.
                expr.range(),
            ));
        }
    };

    // Traverse the union, collect all diagnostic members
    traverse_union_and_optional(&mut check_for_duplicate_members, checker.semantic(), expr);

    if diagnostics.is_empty() {
        return;
    }

    // Do not reduce `Union[None, ... None]` to avoid introducing a `TypeError` unintentionally
    // e.g. `isinstance(None, Union[None, None])`, if reduced to `isinstance(None, None)`, causes
    // `TypeError: isinstance() arg 2 must be a type, a tuple of types, or a union` to throw.
    if unique_nodes.iter().all(|expr| expr.is_none_literal_expr()) && !optional_present {
        return;
    }

    // Mark [`Fix`] as unsafe when comments are in range.
    let applicability = if checker.comment_ranges().intersects(expr.range()) {
        Applicability::Unsafe
    } else {
        Applicability::Safe
    };

    // Regenerating a t-string from the AST can rewrite interpolation source text
    // (`t"{00}"` becomes `t"{0}"`), which changes `Interpolation.expression` at runtime.
    let preserve_source = unique_nodes.iter().any(|node| contains_tstring(node));

    // Generate the flattened fix once.
    let fix = if let &[edit_expr] = unique_nodes.as_slice() {
        // Generate a [`Fix`] for a single type expression, e.g. `int`.
        let replacement = if preserve_source {
            union_member_source(checker, edit_expr)
        } else {
            checker.generator().expr(edit_expr)
        };
        Some(Fix::applicable_edit(
            Edit::range_replacement(replacement, expr.range()),
            applicability,
        ))
    } else {
        match union_type {
            // See redundant numeric union
            UnionKind::PEP604 => Some(generate_pep604_fix(
                checker,
                unique_nodes,
                expr,
                applicability,
                preserve_source,
            )),
            UnionKind::TypingUnion => {
                // Request `typing.Union`
                let Some(importer) = checker.typing_importer("Union", PythonVersion::lowest())
                else {
                    return;
                };
                if preserve_source {
                    generate_source_preserving_union_fix(
                        checker,
                        &importer,
                        &unique_nodes,
                        expr,
                        applicability,
                    )
                    .ok()
                } else {
                    generate_union_fix(
                        checker.generator(),
                        &importer,
                        unique_nodes,
                        expr,
                        applicability,
                    )
                    .ok()
                }
            }
        }
    };

    if let Some(fix) = fix {
        for diagnostic in &mut diagnostics {
            diagnostic.set_fix(fix.clone());
        }
    }
}

/// Deduplication key for a union member.
///
/// [`ComparableExpr`] ignores trivia and compares parsed values, so `t"{00}"` and
/// `t"{000}"` look identical. T-string interpolations keep the original expression
/// text at runtime, so this key also records that source text.
#[derive(Debug, PartialEq, Eq, Hash)]
struct DuplicateUnionMemberKey<'a> {
    expr: ComparableExpr<'a>,
    tstring_interpolations: Vec<String>,
}

impl<'a> DuplicateUnionMemberKey<'a> {
    fn new(checker: &Checker, expr: &'a Expr) -> Self {
        Self {
            expr: expr.into(),
            tstring_interpolations: tstring_interpolation_expressions(
                expr,
                checker.locator().contents(),
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnionKind {
    /// E.g., `typing.Union[int, str]`
    TypingUnion,
    /// E.g., `int | str`
    PEP604,
}

/// Generate a [`Fix`] for two or more type expressions, e.g. `int | float | complex`.
fn generate_pep604_fix(
    checker: &Checker,
    nodes: Vec<&Expr>,
    annotation: &Expr,
    applicability: Applicability,
    preserve_source: bool,
) -> Fix {
    debug_assert!(nodes.len() >= 2, "At least two nodes required");

    let replacement = if preserve_source {
        let mut replacement = String::new();
        for (index, node) in nodes.iter().enumerate() {
            if index > 0 {
                replacement.push_str(" | ");
            }
            replacement.push_str(&union_member_source(checker, node));
        }
        replacement
    } else {
        let new_expr = nodes
            .into_iter()
            .fold(None, |acc: Option<Expr>, right: &Expr| {
                if let Some(left) = acc {
                    Some(Expr::BinOp(ExprBinOp {
                        left: Box::new(left),
                        op: Operator::BitOr,
                        right: Box::new(right.clone()),
                        range: TextRange::default(),
                        node_index: ruff_python_ast::AtomicNodeIndex::NONE,
                    }))
                } else {
                    Some(right.clone())
                }
            })
            .unwrap();
        checker.generator().expr(&new_expr)
    };

    Fix::applicable_edit(
        Edit::range_replacement(replacement, annotation.range()),
        applicability,
    )
}

/// Generate a [`Fix`] that rebuilds `typing.Union[...]` from the original member source.
fn generate_source_preserving_union_fix(
    checker: &Checker,
    importer: &TypingImporter,
    nodes: &[&Expr],
    annotation: &Expr,
    applicability: Applicability,
) -> anyhow::Result<Fix> {
    debug_assert!(nodes.len() >= 2, "At least two nodes required");

    let (import_edit, binding) = importer.import(annotation.start())?;
    let mut replacement = format!("{binding}[");
    for (index, node) in nodes.iter().enumerate() {
        if index > 0 {
            replacement.push_str(", ");
        }
        replacement.push_str(&union_member_source(checker, node));
    }
    replacement.push(']');

    Ok(Fix::applicable_edits(
        Edit::range_replacement(replacement, annotation.range()),
        [import_edit],
        applicability,
    ))
}

static VIRTUAL_NONE_LITERAL: Expr = Expr::NoneLiteral(ExprNoneLiteral {
    node_index: AtomicNodeIndex::NONE,
    range: TextRange::new(TextSize::new(0), TextSize::new(0)),
});

fn is_optional_type(checker: &Checker, expr: &Expr) -> bool {
    checker.semantic().match_typing_expr(expr, "Optional")
}

fn contains_tstring(expr: &Expr) -> bool {
    any_over_expr(expr, Expr::is_t_string_expr)
}

fn union_member_display(checker: &Checker, expr: &Expr) -> String {
    if contains_tstring(expr) {
        union_member_source(checker, expr)
    } else {
        checker.generator().expr(expr)
    }
}

fn union_member_source(checker: &Checker, expr: &Expr) -> String {
    // The virtual `None` inserted for `Optional` has an empty range.
    if expr.range().is_empty() {
        "None".to_string()
    } else {
        checker.locator().slice(expr).to_string()
    }
}

/// Collect t-string interpolation expression text in source order.
///
/// Nested t-strings inside interpolation expressions, including those that appear
/// in a format specifier, are visited by [`any_over_expr`]. Format-specifier
/// interpolations themselves are not recorded: [PEP 750] evaluates them eagerly,
/// so `t"{x:{00}}"` and `t"{x:{000}}"` both produce `format_spec='0'`.
///
/// [PEP 750]: https://peps.python.org/pep-0750/
fn tstring_interpolation_expressions(expr: &Expr, source: &str) -> Vec<String> {
    let mut expressions = Vec::new();
    any_over_expr(expr, |expr| {
        if let Expr::TString(tstring) = expr {
            for element in tstring.value.elements() {
                if let InterpolatedStringElement::Interpolation(interpolation) = element {
                    expressions.push(tstring_interpolation_expression(interpolation, source));
                }
            }
        }
        false
    });
    expressions
}

/// Return the interpolation `expression` text as defined by
/// [`string.templatelib.Interpolation.expression`](https://docs.python.org/3.14/library/string.templatelib.html#string.templatelib.Interpolation.expression).
///
/// The text includes whitespace inside the curly braces and ends before the first
/// conversion, format specifier, or debug `=`.
fn tstring_interpolation_expression(
    interpolation: &ast::InterpolatedElement,
    source: &str,
) -> String {
    let range = interpolation.range();
    if range.len() < TextSize::new(2) {
        return String::new();
    }

    let start = range.start() + TextSize::new(1);
    let mut end = range.end() - TextSize::new(1);
    if let Some(format_spec) = interpolation.format_spec.as_deref() {
        // `format_spec.range` starts after the `:`.
        end = format_spec.range.start() - TextSize::new(1);
    }

    let mut text = &source[usize::from(start)..usize::from(end)];
    if let Some(conversion) = interpolation.conversion.to_char() {
        let suffix_len = 1 + conversion.len_utf8();
        if text.len() >= suffix_len {
            text = &text[..text.len() - suffix_len];
        }
    }
    if interpolation.debug_text.is_some() {
        text = text.strip_suffix('=').unwrap_or(text);
    }

    normalize_newlines(text)
}

fn normalize_newlines(contents: &str) -> String {
    if contents.contains('\r') {
        contents.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        contents.to_string()
    }
}

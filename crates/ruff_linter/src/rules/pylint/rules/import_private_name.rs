use std::borrow::Cow;

use itertools::Itertools;

use ruff_macros::{ViolationMetadata, derive_message_formats};
use ruff_python_ast::{self as ast, helpers::is_dunder, name::QualifiedName};
use ruff_python_semantic::{
    AnyImport, BindingId, BindingKind, FromImport, Import, Imported, ResolvedReference, Scope,
    SubmoduleImport,
};
use ruff_python_trivia::{SimpleTokenKind, SimpleTokenizer};
use ruff_text_size::Ranged;

use crate::Violation;
use crate::checkers::ast::Checker;
use crate::codes::Category;
use crate::package::PackageRoot;
use crate::rules::pylint::helpers::is_underscore_prefixed_public_member;

/// ## What it does
/// Checks for import statements that import a private name (a name starting
/// with an underscore `_`) from another module.
///
/// ## Why is this bad?
/// [PEP 8] states that names starting with an underscore are private. Thus,
/// they are not intended to be used outside of the module in which they are
/// defined.
///
/// Further, as private imports are not considered part of the public API, they
/// are prone to unexpected changes, especially outside of semantic versioning.
///
/// Instead, consider using the public API of the module.
///
/// This rule ignores private name imports that are exclusively used in type
/// annotations. Ideally, types would be public; however, this is not always
/// possible when using third-party libraries.
///
/// ## Known problems
/// Does not ignore private name imports from within the module that defines
/// the private name if the module is defined with [PEP 420] namespace packages
/// (i.e., directories that omit the `__init__.py` file). Namespace packages
/// must be configured via the [`namespace-packages`] setting.
///
/// ## Example
/// ```python
/// from foo import _bar
/// ```
///
/// ## Options
/// - `namespace-packages`
///
/// ## References
/// - [PEP 8: Naming Conventions](https://peps.python.org/pep-0008/#naming-conventions)
/// - [Semantic Versioning](https://semver.org/)
///
/// [PEP 8]: https://peps.python.org/pep-0008/
/// [PEP 420]: https://peps.python.org/pep-0420/
#[derive(ViolationMetadata)]
#[violation_metadata(preview_since = "v0.1.14", category = Category::Pedantic)]
pub(crate) struct ImportPrivateName {
    name: String,
    module: Option<String>,
}

impl Violation for ImportPrivateName {
    #[derive_message_formats]
    fn message(&self) -> String {
        let ImportPrivateName { name, module } = self;
        match module {
            Some(module) => {
                format!("Private name import `{name}` from external module `{module}`")
            }
            None => format!("Private name import `{name}`"),
        }
    }
}

/// PLC2701
pub(crate) fn import_private_name(checker: &Checker, scope: &Scope) {
    // Include shadowed submodule imports. Unaliased `import foo.bar` binds the
    // root name `foo`, so a later sibling such as `import foo.baz` would
    // otherwise hide an earlier private import. Other import styles keep the
    // previous live-binding behavior when the imported name is later rebound.
    for (name, binding_id) in scope.all_bindings() {
        let binding = checker.semantic().binding(binding_id);
        let Some(import) = binding.as_any_import() else {
            continue;
        };

        if !matches!(import, AnyImport::SubmoduleImport(_)) && scope.get(name) != Some(binding_id) {
            continue;
        }

        // Unaliased dotted imports (`import foo.bar`) are stored as submodule imports.
        // Check them with the same private-name logic as `import foo.bar as bar` and
        // `from foo import bar` so PLC2701 does not depend on import style.
        let import_info = match import {
            AnyImport::Import(import) => ImportInfo::from(import),
            AnyImport::FromImport(import) => ImportInfo::from(import),
            AnyImport::SubmoduleImport(import) => ImportInfo::from(import),
        };

        let Some(root_module) = import_info.module_name.first() else {
            continue;
        };

        // Relative imports are not a public API.
        // Ex) `from . import foo`
        if import_info.module_name.starts_with(&["."]) {
            continue;
        }

        // We can also ignore dunder names.
        // Ex) `from __future__ import annotations`
        // Ex) `from foo import __version__`
        if is_dunder(root_module) || is_dunder(&import_info.member_name) {
            continue;
        }

        // Ignore private imports from the same module.
        // Ex) `from foo import _bar` within `foo/baz.py`
        if checker
            .package()
            .map(PackageRoot::path)
            .is_some_and(|path| path.ends_with(root_module))
        {
            continue;
        }

        // Ignore public imports; require at least one private name.
        // Ex) `from foo import bar`
        let Some((index, private_name)) = import_info
            .qualified_name
            .segments()
            .iter()
            .find_position(|name| name.starts_with('_') && !is_dunder(name))
        else {
            continue;
        };

        if is_underscore_prefixed_public_member(import_info.qualified_name) {
            continue;
        }

        // Ignore private imports used exclusively for typing. Sibling
        // `import foo.bar` statements share the root binding `foo`, so the
        // typing check has to look at which attribute each reference uses.
        let typing_only = if matches!(import, AnyImport::SubmoduleImport(_)) {
            submodule_import_is_typing_only(
                checker,
                scope,
                name,
                binding_id,
                import_info.qualified_name,
            )
        } else {
            import_is_typing_only(checker, [binding_id])
        };
        if typing_only {
            continue;
        }

        let name = (*private_name).to_string();
        let module = if index > 0 {
            Some(import_info.qualified_name.segments()[..index].join("."))
        } else {
            None
        };
        let range = match binding.source.map(|id| checker.semantic().statement(id)) {
            Some(ast::Stmt::ImportFrom(ast::StmtImportFrom { module, names, .. })) => {
                if index < import_info.module_name.len() {
                    module.as_ref().map_or(binding.range(), |module| {
                        SimpleTokenizer::starts_at(module.start(), checker.locator().contents())
                            .skip_trivia()
                            .find(|token| {
                                token.kind == SimpleTokenKind::Name
                                    && checker.locator().slice(token.range()) == *private_name
                            })
                            .map_or(binding.range(), |token| token.range())
                    })
                } else {
                    names
                        .iter()
                        .find(|alias| alias.name.as_str() == import_info.member_name)
                        .map_or(binding.range(), |alias| alias.name.range())
                }
            }
            _ => binding.range(),
        };

        checker.report_diagnostic(ImportPrivateName { name, module }, range);
    }
}

/// Returns `true` if the [`ResolvedReference`] is in a typing context.
fn is_typing(reference: &ResolvedReference) -> bool {
    reference.in_typing_context() || reference.in_runtime_evaluated_annotation()
}

/// Returns `true` if `binding_id` is a submodule import used only through
/// typing references to its own qualified path.
///
/// Sibling imports share the root name. A runtime reference such as
/// `print(foo.public)` counts only for `import foo.public`, and a typing
/// reference such as `x: foo._Private` counts only for `import foo._Private`.
/// A bare runtime reference such as `print(foo)` is treated as a use of every
/// sibling. A non-import rebind ends the sibling walk.
fn submodule_import_is_typing_only(
    checker: &Checker,
    scope: &Scope,
    name: &str,
    binding_id: BindingId,
    qualified_name: &QualifiedName,
) -> bool {
    let mut saw_reference = false;
    for id in sibling_submodule_bindings(checker, scope, name, binding_id) {
        for reference_id in checker.semantic().binding(id).references() {
            let reference = checker.semantic().reference(reference_id);
            match submodule_reference_use(checker, reference, qualified_name.segments()) {
                SubmoduleReferenceUse::Unrelated => {}
                SubmoduleReferenceUse::Typing => saw_reference = true,
                SubmoduleReferenceUse::Runtime => return false,
            }
        }
    }
    saw_reference
}

/// Returns this submodule import and any later sibling submodule imports that
/// still share its root binding.
fn sibling_submodule_bindings(
    checker: &Checker,
    scope: &Scope,
    name: &str,
    binding_id: BindingId,
) -> Vec<BindingId> {
    let Some(live) = scope.get(name) else {
        return vec![binding_id];
    };
    if live == binding_id {
        return vec![binding_id];
    }

    let mut binding_ids = Vec::new();
    for id in scope.shadowed_bindings(live) {
        if id == binding_id {
            binding_ids.push(id);
            return binding_ids;
        }
        if !matches!(
            checker.semantic().binding(id).kind,
            BindingKind::SubmoduleImport(_)
        ) {
            return vec![binding_id];
        }
        binding_ids.push(id);
    }

    vec![binding_id]
}

#[derive(Clone, Copy)]
enum SubmoduleReferenceUse {
    Unrelated,
    Typing,
    Runtime,
}

/// Classifies one reference to a submodule import's root name.
fn submodule_reference_use(
    checker: &Checker,
    reference: &ResolvedReference,
    import_segments: &[&str],
) -> SubmoduleReferenceUse {
    let typing = is_typing(reference);
    let matched = match reference_attribute_segments(checker, reference) {
        // A bare `foo` reference, or a reference we cannot resolve to an
        // attribute chain, is treated as a use of every sibling import.
        None => true,
        Some(segments) if segments.len() == 1 => true,
        Some(segments) => segments.starts_with(import_segments),
    };

    if !matched {
        SubmoduleReferenceUse::Unrelated
    } else if typing {
        SubmoduleReferenceUse::Typing
    } else {
        SubmoduleReferenceUse::Runtime
    }
}

/// Returns the attribute chain of `reference`, such as `foo._Private.sub`.
fn reference_attribute_segments<'a>(
    checker: &'a Checker,
    reference: &ResolvedReference,
) -> Option<Vec<&'a str>> {
    let mut expr_id = reference.expression_id()?;
    let expr = checker.semantic().expression(expr_id)?;
    let name = expr.as_name_expr()?;
    let mut segments = vec![name.id.as_str()];
    let mut current_range = expr.range();

    while let Some(parent_id) = checker.semantic().parent_expression_id(expr_id) {
        let parent = checker.semantic().expression(parent_id)?;
        let ast::Expr::Attribute(attr) = parent else {
            break;
        };
        if attr.value.range() != current_range {
            break;
        }
        segments.push(attr.attr.as_str());
        expr_id = parent_id;
        current_range = parent.range();
    }

    Some(segments)
}

/// Returns `true` if any of `binding_ids` is referenced and every reference is
/// in a typing context.
fn import_is_typing_only(
    checker: &Checker,
    binding_ids: impl IntoIterator<Item = BindingId>,
) -> bool {
    let mut saw_reference = false;
    for binding_id in binding_ids {
        for reference_id in checker.semantic().binding(binding_id).references() {
            saw_reference = true;
            if !is_typing(checker.semantic().reference(reference_id)) {
                return false;
            }
        }
    }
    saw_reference
}

#[expect(clippy::struct_field_names)]
struct ImportInfo<'a> {
    module_name: &'a [&'a str],
    member_name: Cow<'a, str>,
    qualified_name: &'a QualifiedName<'a>,
}

impl<'a> From<&'a FromImport<'_>> for ImportInfo<'a> {
    fn from(import: &'a FromImport) -> Self {
        let module_name = import.module_name();
        let member_name = import.member_name();
        let qualified_name = import.qualified_name();
        Self {
            module_name,
            member_name,
            qualified_name,
        }
    }
}

impl<'a> From<&'a Import<'_>> for ImportInfo<'a> {
    fn from(import: &'a Import) -> Self {
        let module_name = import.module_name();
        let member_name = import.member_name();
        let qualified_name = import.qualified_name();
        Self {
            module_name,
            member_name,
            qualified_name,
        }
    }
}

impl<'a> From<&'a SubmoduleImport<'_>> for ImportInfo<'a> {
    fn from(import: &'a SubmoduleImport) -> Self {
        let module_name = import.module_name();
        let member_name = import.member_name();
        let qualified_name = import.qualified_name();
        Self {
            module_name,
            member_name,
            qualified_name,
        }
    }
}

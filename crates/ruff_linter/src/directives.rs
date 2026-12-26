//! Extract `# noqa`, `# isort: skip`, and `# TODO` directives from tokenized source.

use std::iter::Peekable;
use std::str::FromStr;

use bitflags::bitflags;

use ruff_python_ast::token::{Token, TokenKind, Tokens};
use ruff_python_index::Indexer;
use ruff_python_trivia::CommentRanges;
use ruff_source_file::LineRanges;
use ruff_text_size::{Ranged, TextLen, TextRange, TextSize};

use crate::Locator;
use crate::comments::shebang::leading_shebang_range;
use crate::noqa::NoqaMapping;
use crate::registry::LintSource;
use crate::settings::LinterSettings;

bitflags! {
    #[derive(Debug, Copy, Clone)]
    pub struct Flags: u8 {
        const NOQA  = 1 << 0;
        const ISORT = 1 << 1;
    }
}

impl Flags {
    pub fn from_settings(settings: &LinterSettings) -> Self {
        if settings
            .rules
            .any_enabled_in(LintSource::Imports.rule_set())
        {
            Self::NOQA | Self::ISORT
        } else {
            Self::NOQA
        }
    }
}

#[derive(Default, Debug)]
pub struct IsortDirectives {
    /// Ranges for which sorting is disabled
    pub(crate) exclusions: Vec<TextRange>,
    /// Text positions at which splits should be inserted
    pub(crate) splits: Vec<TextSize>,
    pub(crate) skip_file: bool,
}

pub struct Directives {
    pub noqa_line_for: NoqaMapping,
    pub isort: IsortDirectives,
}

pub fn extract_directives(
    tokens: &Tokens,
    flags: Flags,
    locator: &Locator,
    indexer: &Indexer,
) -> Directives {
    Directives {
        noqa_line_for: if flags.intersects(Flags::NOQA) {
            extract_noqa_line_for(tokens, locator, indexer)
        } else {
            NoqaMapping::default()
        },
        isort: if flags.intersects(Flags::ISORT) {
            extract_isort_directives(locator, indexer.comment_ranges())
        } else {
            IsortDirectives::default()
        },
    }
}

struct SortedMergeIter<L, R, Item>
where
    L: Iterator<Item = Item>,
    R: Iterator<Item = Item>,
{
    left: Peekable<L>,
    right: Peekable<R>,
}

impl<L, R, Item> Iterator for SortedMergeIter<L, R, Item>
where
    L: Iterator<Item = Item>,
    R: Iterator<Item = Item>,
    Item: Ranged,
{
    type Item = Item;

    fn next(&mut self) -> Option<Self::Item> {
        match (self.left.peek(), self.right.peek()) {
            (Some(left), Some(right)) => {
                if left.start() <= right.start() {
                    Some(self.left.next().unwrap())
                } else {
                    Some(self.right.next().unwrap())
                }
            }
            (Some(_), None) => Some(self.left.next().unwrap()),
            (None, Some(_)) => Some(self.right.next().unwrap()),
            (None, None) => None,
        }
    }
}

/// Extract a mapping from logical line to noqa line.
fn extract_noqa_line_for(tokens: &Tokens, locator: &Locator, indexer: &Indexer) -> NoqaMapping {
    let mut string_mappings = Vec::new();

    for token in tokens {
        match token.kind() {
            // For multi-line strings, we expect `noqa` directives on the last line of the string.
            TokenKind::String if token.is_triple_quoted_string() => {
                if locator.contains_line_break(token.range()) {
                    string_mappings.push(TextRange::new(
                        locator.line_start(token.start()),
                        token.end(),
                    ));
                }
            }

            _ => {}
        }
    }

    let shebang_mapping = leading_shebang_range(locator.contents(), tokens);

    // The capacity allocated here might be more than we need if there are
    // nested interpolated strings.
    let mut interpolated_string_mappings =
        Vec::with_capacity(indexer.interpolated_string_ranges().len());

    // For nested interpolated strings, we expect `noqa` directives on the last line of the
    // outermost interpolated string. The last interpolated string range will be used to skip over
    // the inner interpolated strings.
    let mut last_interpolated_string_range: TextRange = TextRange::default();
    for interpolated_string_range in indexer.interpolated_string_ranges().values() {
        if !locator.contains_line_break(*interpolated_string_range) {
            continue;
        }
        if last_interpolated_string_range.contains_range(*interpolated_string_range) {
            continue;
        }
        let new_range = TextRange::new(
            locator.line_start(interpolated_string_range.start()),
            interpolated_string_range.end(),
        );
        interpolated_string_mappings.push(new_range);
        last_interpolated_string_range = new_range;
    }

    let mut continuation_mappings = Vec::new();

    // For continuations, we expect `noqa` directives on the last line of the
    // continuation.
    let mut last: Option<TextRange> = None;
    for continuation_line in indexer.continuation_line_starts() {
        let line_end = locator.full_line_end(*continuation_line);
        if let Some(last_range) = last.take() {
            if last_range.end() == *continuation_line {
                last = Some(TextRange::new(last_range.start(), line_end));
                continue;
            }
            // new continuation
            continuation_mappings.push(last_range);
        }

        last = Some(TextRange::new(*continuation_line, line_end));
    }

    if let Some(last_range) = last.take() {
        continuation_mappings.push(last_range);
    }

    // Merge the mappings in sorted order
    let mut mappings = NoqaMapping::with_capacity(
        continuation_mappings.len()
            + string_mappings.len()
            + interpolated_string_mappings.len()
            + usize::from(shebang_mapping.is_some()),
    );

    // A wrapped `def` / `async def` header can carry a `# noqa` on its closing line. Unlike
    // backslash continuations, the opening line is not remapped: a `# noqa` on the `def` line
    // must keep working, and a `# noqa` on the closing `):` line must also suppress diagnostics
    // reported on the function name.
    for (range, last_line_offset) in wrapped_function_headers(tokens, locator) {
        mappings.push_wrapped_function_header(range, last_line_offset);
    }

    let all_mappings = SortedMergeIter {
        left: interpolated_string_mappings.into_iter().peekable(),
        right: string_mappings.into_iter().peekable(),
    };
    let all_mappings = SortedMergeIter {
        left: all_mappings.peekable(),
        right: continuation_mappings.into_iter().peekable(),
    };

    if let Some(mapping) = shebang_mapping {
        mappings.push_mapping(mapping);
    }
    for mapping in all_mappings {
        mappings.push_mapping(mapping);
    }

    mappings
}

/// Return wrapped `def` and `async def` headers that span more than one physical line.
///
/// Each entry is the physical line containing the function name and an offset on the last
/// physical line of the header. Header diagnostics such as `PLR0913` are reported on the
/// function name, so only that line consults a `# noqa` on the closing `):` or `-> Ret:` line.
fn wrapped_function_headers(tokens: &Tokens, locator: &Locator) -> Vec<(TextRange, TextSize)> {
    let tokens = &**tokens;
    let mut headers = Vec::new();

    for (index, token) in tokens.iter().enumerate() {
        if token.kind() == TokenKind::Def
            && let Some(header) = wrapped_function_header(tokens, index, locator)
        {
            headers.push(header);
        }
    }

    headers
}

/// Parse one `def` header and, if it wraps, return the function-name line and closing-line offset.
fn wrapped_function_header(
    tokens: &[Token],
    def_index: usize,
    locator: &Locator,
) -> Option<(TextRange, TextSize)> {
    let mut index = next_header_token(tokens, def_index + 1)?;
    // Soft keywords such as `match` are identifiers in this position, but the raw token
    // stream still uses the keyword token kind.
    let name = &tokens[index];
    if matches!(
        name.kind(),
        TokenKind::Lpar | TokenKind::Lsqb | TokenKind::Colon | TokenKind::EndOfFile
    ) {
        return None;
    }

    index = next_header_token(tokens, index + 1)?;
    if tokens[index].kind() == TokenKind::Lsqb {
        index = skip_balanced(tokens, index)?;
        index = next_header_token(tokens, index)?;
    }
    if tokens[index].kind() != TokenKind::Lpar {
        return None;
    }
    index = skip_balanced(tokens, index)?;
    index = next_header_token(tokens, index)?;

    if tokens[index].kind() == TokenKind::Rarrow {
        index = skip_return_annotation(tokens, index + 1)?;
    }
    if tokens[index].kind() != TokenKind::Colon {
        return None;
    }

    let name_line_start = locator.line_start(name.start());
    let closing_line_start = locator.line_start(tokens[index].start());
    if name_line_start == closing_line_start {
        return None;
    }

    Some((
        TextRange::new(name_line_start, locator.full_line_end(name.start())),
        closing_line_start,
    ))
}

/// Return the next token that can appear in a function header, skipping trivia and indentation.
fn next_header_token(tokens: &[Token], mut index: usize) -> Option<usize> {
    while let Some(token) = tokens.get(index) {
        if !matches!(
            token.kind(),
            TokenKind::Comment
                | TokenKind::Newline
                | TokenKind::NonLogicalNewline
                | TokenKind::Indent
                | TokenKind::Dedent
        ) {
            return Some(index);
        }
        index += 1;
    }
    None
}

/// Skip a balanced `(...)`, `[...]`, or `{...}` group and return the index after its closer.
fn skip_balanced(tokens: &[Token], open_index: usize) -> Option<usize> {
    let mut depth = 0u32;
    for (index, token) in tokens.iter().enumerate().skip(open_index) {
        match token.kind() {
            TokenKind::Lpar | TokenKind::Lsqb | TokenKind::Lbrace => {
                depth = depth.saturating_add(1);
            }
            TokenKind::Rpar | TokenKind::Rsqb | TokenKind::Rbrace => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            TokenKind::EndOfFile => return None,
            _ => {}
        }
    }
    None
}

/// Return the index of the `:` that ends a return annotation starting at `index`.
fn skip_return_annotation(tokens: &[Token], mut index: usize) -> Option<usize> {
    let mut depth = 0u32;
    while let Some(token) = tokens.get(index) {
        match token.kind() {
            TokenKind::Lpar | TokenKind::Lsqb | TokenKind::Lbrace => {
                depth = depth.saturating_add(1);
            }
            TokenKind::Rpar | TokenKind::Rsqb | TokenKind::Rbrace => {
                depth = depth.saturating_sub(1);
            }
            TokenKind::Colon if depth == 0 => return Some(index),
            TokenKind::Newline | TokenKind::EndOfFile if depth == 0 => return None,
            _ => {}
        }
        index += 1;
    }
    None
}

/// Extract a set of ranges over which to disable isort.
fn extract_isort_directives(locator: &Locator, comment_ranges: &CommentRanges) -> IsortDirectives {
    let mut exclusions: Vec<TextRange> = Vec::default();
    let mut splits: Vec<TextSize> = Vec::default();
    let mut off: Option<TextSize> = None;

    for range in comment_ranges {
        let comment_text = locator.slice(range);

        // `isort` allows for `# isort: skip` and `# isort: skip_file` to include or
        // omit a space after the colon. The remaining action comments are
        // required to include the space, and must appear on their own lines.
        let comment_text = comment_text.trim_end();
        if matches!(comment_text, "# isort: split" | "# ruff: isort: split") {
            splits.push(range.start());
        } else if matches!(
            comment_text,
            "# isort: skip_file"
                | "# isort:skip_file"
                | "# ruff: isort: skip_file"
                | "# ruff: isort:skip_file"
        ) {
            return IsortDirectives {
                skip_file: true,
                ..IsortDirectives::default()
            };
        } else if off.is_some() {
            if comment_text == "# isort: on" || comment_text == "# ruff: isort: on" {
                if let Some(exclusion_start) = off {
                    exclusions.push(TextRange::new(exclusion_start, range.start()));
                }
                off = None;
            }
        } else {
            if comment_text.contains("isort: skip") || comment_text.contains("isort:skip") {
                exclusions.push(locator.line_range(range.start()));
            } else if comment_text == "# isort: off" || comment_text == "# ruff: isort: off" {
                off = Some(range.start());
            }
        }
    }

    if let Some(start) = off {
        // Enforce unterminated `isort: off`.
        exclusions.push(TextRange::new(start, locator.contents().text_len()));
    }

    IsortDirectives {
        exclusions,
        splits,
        ..IsortDirectives::default()
    }
}

/// A comment that contains a [`TodoDirective`]
pub(crate) struct TodoComment<'a> {
    /// The comment's text
    pub(crate) content: &'a str,
    /// The directive found within the comment.
    pub(crate) directive: TodoDirective<'a>,
    /// The comment's actual [`TextRange`].
    pub(crate) range: TextRange,
    /// The comment range's position in [`Indexer::comment_ranges`]
    pub(crate) range_index: usize,
}

impl<'a> TodoComment<'a> {
    /// Attempt to transform a normal comment into a [`TodoComment`].
    pub(crate) fn from_comment(
        content: &'a str,
        range: TextRange,
        range_index: usize,
    ) -> Option<Self> {
        TodoDirective::from_comment(content, range).map(|directive| Self {
            content,
            directive,
            range,
            range_index,
        })
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct TodoDirective<'a> {
    /// The actual directive
    pub(crate) content: &'a str,
    /// The directive's [`TextRange`] in the file.
    pub(crate) range: TextRange,
    /// The directive's kind: HACK, XXX, FIXME, or TODO.
    pub(crate) kind: TodoDirectiveKind,
}

impl<'a> TodoDirective<'a> {
    /// Extract a [`TodoDirective`] from a comment.
    pub(crate) fn from_comment(comment: &'a str, comment_range: TextRange) -> Option<Self> {
        let mut subset = comment;

        // Loop over `#`-delimited sections of the comment to check for directives. This will
        // correctly handle cases like `# foo # TODO`.
        loop {
            let trimmed = subset.trim_start_matches('#').trim_start();

            // Find the first word. Don't use split by whitespace because that would include the `:` character
            // in `TODO:`
            let first_word = trimmed.split(|c: char| !c.is_alphanumeric()).next()?;

            // If we detect a TodoDirectiveKind variant substring in the comment, construct and
            // return the appropriate TodoDirective
            if let Ok(directive_kind) = first_word.parse::<TodoDirectiveKind>() {
                let range = comment.substr_range(first_word)?;
                let first_word_range = TextRange::new(
                    TextSize::try_from(range.start).ok()?,
                    TextSize::try_from(range.end).ok()?,
                );

                return Some(Self {
                    content: first_word,
                    range: first_word_range + comment_range.start(),
                    kind: directive_kind,
                });
            }

            // Shrink the subset to check for the next phrase starting with "#".
            subset = &trimmed[trimmed.find('#')?..];
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum TodoDirectiveKind {
    Todo,
    Fixme,
    Xxx,
    Hack,
}

impl FromStr for TodoDirectiveKind {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "fixme" => Ok(TodoDirectiveKind::Fixme),
            "hack" => Ok(TodoDirectiveKind::Hack),
            "todo" => Ok(TodoDirectiveKind::Todo),
            "xxx" => Ok(TodoDirectiveKind::Xxx),
            _ => Err(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use ruff_python_index::Indexer;
    use ruff_python_parser::parse_module;
    use ruff_python_trivia::CommentRanges;
    use ruff_source_file::LineRanges;
    use ruff_text_size::{TextLen, TextRange, TextSize};

    use crate::Locator;
    use crate::directives::{
        TodoDirective, TodoDirectiveKind, extract_isort_directives, extract_noqa_line_for,
    };
    use crate::noqa::NoqaMapping;

    use super::IsortDirectives;

    fn noqa_mappings(contents: &str) -> NoqaMapping {
        let parsed = parse_module(contents).unwrap();
        let locator = Locator::new(contents);
        let indexer = Indexer::from_tokens(parsed.tokens(), locator.contents());

        extract_noqa_line_for(parsed.tokens(), &locator, &indexer)
    }

    #[test]
    fn noqa_extraction() {
        let contents = "x = 1
y = 2 \
    + 1
z = x + 1";

        assert_eq!(noqa_mappings(contents).remap_ranges(), &[]);

        let contents = "
x = 1
y = 2
z = x + 1";
        assert_eq!(noqa_mappings(contents).remap_ranges(), &[]);

        let contents = "x = 1
y = 2
z = x + 1
        ";
        assert_eq!(noqa_mappings(contents).remap_ranges(), &[]);

        let contents = "x = 1

y = 2
z = x + 1
        ";
        assert_eq!(noqa_mappings(contents).remap_ranges(), &[]);

        let contents = "x = '''abc
def
ghi
'''
y = 2
z = x + 1";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(0), TextSize::from(22))]
        );

        let contents = "x = 1
y = '''abc
def
ghi
'''
z = 2";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(6), TextSize::from(28))]
        );

        let contents = "x = 1
y = '''abc
def
ghi
'''";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(6), TextSize::from(28))]
        );

        let contents = "x = f'abc {
a
    *
        b
}'
y = 2
";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(0), TextSize::from(32))]
        );

        let contents = "x = f'''abc
def
ghi
'''
y = 2
z = x + 1";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(0), TextSize::from(23))]
        );

        let contents = "x = 1
y = f'''abc
def
ghi
'''
z = 2";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(6), TextSize::from(29))]
        );

        let contents = "x = 1
y = f'''abc
def
ghi
'''";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(6), TextSize::from(29))]
        );

        let contents = "x = 1
y = f'''abc
def {f'''nested
fstring''' f'another nested'}
end'''
";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(6), TextSize::from(70))]
        );

        let contents = "x = 1
y = t'''abc
def {f'''nested
interpolated string''' f'another nested'}
end'''
";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(6), TextSize::from(82))]
        );

        let contents = "x = 1
y = f'normal'
z = f'another but {f'nested but {f'still single line'} nested'}'
";
        assert_eq!(noqa_mappings(contents).remap_ranges(), &[]);

        let contents = "x = 1
y = t'normal'
z = t'another but {t'nested but {t'still single line'} nested'}'
";
        assert_eq!(noqa_mappings(contents).remap_ranges(), &[]);

        let contents = "x = 1
y = f'normal'
z = f'another but {t'nested but {f'still single line'} nested'}'
";
        assert_eq!(noqa_mappings(contents).remap_ranges(), &[]);

        let contents = r"x = \
    1";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(0), TextSize::from(6))]
        );

        let contents = r"from foo import \
    bar as baz, \
    qux as quux";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(0), TextSize::from(36))]
        );

        let contents = r"
# Foo
from foo import \
    bar as baz, \
    qux as quux # Baz
x = \
    1
y = \
    2";
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [
                TextRange::new(TextSize::from(7), TextSize::from(43)),
                TextRange::new(TextSize::from(65), TextSize::from(71)),
                TextRange::new(TextSize::from(77), TextSize::from(83)),
            ]
        );

        // https://github.com/astral-sh/ruff/issues/7530
        let contents = r"
assert foo, \
    '''triple-quoted
    string'''
"
        .trim();
        assert_eq!(
            noqa_mappings(contents).remap_ranges(),
            [TextRange::new(TextSize::from(0), TextSize::from(48))]
        );
    }

    #[test]
    fn wrapped_function_header_candidates() {
        // A wrapped `def` header keeps the function name on the opening line and also consults
        // the closing `):` line. Inner parameter lines are not remapped.
        let contents = "\
def foo(
    a,
):
    pass
";
        let mapping = noqa_mappings(contents);
        let locator = Locator::new(contents);
        let def_offset = TextSize::from(4);
        let parameter_offset = TextSize::try_from(contents.find("    a").unwrap()).unwrap();
        let closing_offset = TextSize::try_from(contents.find("):").unwrap()).unwrap();
        let body_offset = TextSize::try_from(contents.find("pass").unwrap()).unwrap();

        assert_eq!(
            mapping.candidate_offsets(def_offset).collect::<Vec<_>>(),
            vec![def_offset, locator.line_start(closing_offset)]
        );
        assert_eq!(
            mapping
                .candidate_offsets(parameter_offset)
                .collect::<Vec<_>>(),
            vec![parameter_offset]
        );
        assert_eq!(
            mapping
                .candidate_offsets(closing_offset)
                .collect::<Vec<_>>(),
            vec![closing_offset]
        );
        assert_eq!(
            mapping.candidate_offsets(body_offset).collect::<Vec<_>>(),
            vec![body_offset]
        );

        // Single-line headers are unchanged.
        let contents = "def foo(a):\n    pass\n";
        let mapping = noqa_mappings(contents);
        let def_offset = TextSize::from(4);
        assert_eq!(
            mapping.candidate_offsets(def_offset).collect::<Vec<_>>(),
            vec![def_offset]
        );

        // Other multiline expressions are not wrapped function headers.
        let contents = "foo(\n    undefined_name\n)\n";
        let mapping = noqa_mappings(contents);
        let call_offset = TextSize::new(0);
        assert_eq!(
            mapping.candidate_offsets(call_offset).collect::<Vec<_>>(),
            vec![call_offset]
        );

        // Comment-only lines remain independent of a following `# noqa`.
        let contents = "# )\n# )  # noqa: ERA001\n";
        let mapping = noqa_mappings(contents);
        assert_eq!(
            mapping
                .candidate_offsets(TextSize::new(0))
                .collect::<Vec<_>>(),
            vec![TextSize::new(0)]
        );
    }

    #[test]
    fn wrapped_async_generic_and_annotated_headers() {
        let contents = "\
async def foo[T](
    value: T
) -> T:
    return value
";
        let mapping = noqa_mappings(contents);
        let locator = Locator::new(contents);
        let name_offset = TextSize::try_from(contents.find("foo").unwrap()).unwrap();
        let closing_offset = TextSize::try_from(contents.find(") -> T:").unwrap()).unwrap();

        assert_eq!(
            mapping.candidate_offsets(name_offset).collect::<Vec<_>>(),
            vec![name_offset, locator.line_start(closing_offset)]
        );
    }

    fn isort_directives(contents: &str) -> IsortDirectives {
        let parsed = parse_module(contents).unwrap();
        let locator = Locator::new(contents);
        let comment_ranges = CommentRanges::from(parsed.tokens());
        extract_isort_directives(&locator, &comment_ranges)
    }

    #[test]
    fn isort_exclusions() {
        let contents = "x = 1
y = 2
z = x + 1";
        assert_eq!(isort_directives(contents).exclusions, Vec::default());

        let contents = "# isort: off
x = 1
y = 2
# isort: on
z = x + 1";
        assert_eq!(
            isort_directives(contents).exclusions,
            Vec::from_iter([TextRange::new(TextSize::from(0), TextSize::from(25))])
        );

        let contents = "# isort: off
x = 1
# isort: off
y = 2
# isort: on
z = x + 1
# isort: on";
        assert_eq!(
            isort_directives(contents).exclusions,
            Vec::from_iter([TextRange::new(TextSize::from(0), TextSize::from(38))])
        );

        let contents = "# isort: off
x = 1
y = 2
z = x + 1";
        assert_eq!(
            isort_directives(contents).exclusions,
            Vec::from_iter([TextRange::at(TextSize::from(0), contents.text_len())])
        );

        let contents = "# isort: skip_file
x = 1
y = 2
z = x + 1";
        assert_eq!(isort_directives(contents).exclusions, Vec::default());

        let contents = "# isort: off
x = 1
# isort: on
y = 2
# isort: skip_file
z = x + 1";
        assert_eq!(isort_directives(contents).exclusions, Vec::default());
    }

    #[test]
    fn isort_splits() {
        let contents = "x = 1
y = 2
z = x + 1";
        assert_eq!(isort_directives(contents).splits, Vec::new());

        let contents = "x = 1
y = 2
# isort: split
z = x + 1";
        assert_eq!(isort_directives(contents).splits, vec![TextSize::from(12)]);

        let contents = "x = 1
y = 2  # isort: split
z = x + 1";
        assert_eq!(isort_directives(contents).splits, vec![TextSize::from(13)]);
    }

    #[test]
    fn todo_directives() {
        let test_comment = "# TODO: todo tag";
        let test_comment_range = TextRange::at(TextSize::new(0), test_comment.text_len());
        let expected = TodoDirective {
            content: "TODO",
            range: TextRange::new(TextSize::new(2), TextSize::new(6)),
            kind: TodoDirectiveKind::Todo,
        };
        assert_eq!(
            expected,
            TodoDirective::from_comment(test_comment, test_comment_range).unwrap()
        );

        let test_comment = "#TODO: todo tag";
        let test_comment_range = TextRange::at(TextSize::new(0), test_comment.text_len());
        let expected = TodoDirective {
            content: "TODO",
            range: TextRange::new(TextSize::new(1), TextSize::new(5)),
            kind: TodoDirectiveKind::Todo,
        };
        assert_eq!(
            expected,
            TodoDirective::from_comment(test_comment, test_comment_range).unwrap()
        );

        let test_comment = "# fixme: fixme tag";
        let test_comment_range = TextRange::at(TextSize::new(0), test_comment.text_len());
        let expected = TodoDirective {
            content: "fixme",
            range: TextRange::new(TextSize::new(2), TextSize::new(7)),
            kind: TodoDirectiveKind::Fixme,
        };
        assert_eq!(
            expected,
            TodoDirective::from_comment(test_comment, test_comment_range).unwrap()
        );

        let test_comment = "# noqa # TODO: todo";
        let test_comment_range = TextRange::at(TextSize::new(0), test_comment.text_len());
        let expected = TodoDirective {
            content: "TODO",
            range: TextRange::new(TextSize::new(9), TextSize::new(13)),
            kind: TodoDirectiveKind::Todo,
        };
        assert_eq!(
            expected,
            TodoDirective::from_comment(test_comment, test_comment_range).unwrap()
        );

        // The Kelvin sign lowercases to `k`, but takes three bytes in the source.
        let test_comment = "# noqa # HAC\u{212A}: hack tag";
        let test_comment_range = TextRange::at(TextSize::new(0), test_comment.text_len());
        let expected = TodoDirective {
            content: "HAC\u{212A}",
            range: TextRange::new(TextSize::new(9), TextSize::new(15)),
            kind: TodoDirectiveKind::Hack,
        };
        assert_eq!(
            expected,
            TodoDirective::from_comment(test_comment, test_comment_range).unwrap()
        );

        let test_comment = "# no directive";
        let test_comment_range = TextRange::at(TextSize::new(0), test_comment.text_len());
        assert_eq!(
            None,
            TodoDirective::from_comment(test_comment, test_comment_range)
        );
    }
}

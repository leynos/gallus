//! The indentation adapter and page-structure parser.
//!
//! Galen's page syntax is line and indentation oriented, so the structural
//! pass makes the indentation transitions explicit instead of hiding them in a
//! character grammar. Only spaces indent; a tab is a located syntax error.
//! Each accepted line keeps its byte span in the original source, and each
//! predicate keeps its text as a lexical island for the token parser.

use super::{ContractError, Span, lower::no_assertions, name::validate_object_name};

/// One non-blank source line with its indentation removed.
#[derive(Debug, Clone)]
struct Line {
    number: u32,
    text: String,
    text_span: Span,
    indent: usize,
}

/// One object declaration from `@objects`.
#[derive(Debug, Clone)]
pub(crate) struct LocatedObject {
    pub(crate) name: String,
    pub(crate) name_span: Span,
    pub(crate) locator_type: String,
    pub(crate) selector: String,
    pub(crate) selector_span: Span,
    pub(crate) line: u32,
}

/// One object block within a section.
#[derive(Debug, Clone)]
pub(crate) struct LocatedBlock {
    pub(crate) name: String,
    pub(crate) name_span: Span,
    pub(crate) line: u32,
    pub(crate) predicates: Vec<LocatedPredicate>,
}

/// One predicate line.
#[derive(Debug, Clone)]
pub(crate) struct LocatedPredicate {
    pub(crate) text: String,
    pub(crate) span: Span,
    pub(crate) line: u32,
}

/// One named section.
#[derive(Debug, Clone)]
pub(crate) struct LocatedSection {
    pub(crate) name: String,
    pub(crate) span: Span,
    pub(crate) line: u32,
    pub(crate) blocks: Vec<LocatedBlock>,
}

/// The structural tree, before semantic lowering.
///
/// `header_line` and `header_end` locate the `@objects` header, where a missing
/// object declaration was expected; `end_line` and `end_span` locate the end of
/// the source, where a missing section was expected.
#[derive(Debug, Clone)]
pub(crate) struct LocatedPage {
    pub(crate) objects: Vec<LocatedObject>,
    pub(crate) sections: Vec<LocatedSection>,
    pub(crate) header_line: u32,
    pub(crate) header_end: Span,
    pub(crate) end_line: u32,
    pub(crate) end_span: Span,
}

const OBJECT_HEADER: &str = "@objects";

/// Parses the page structure, consuming the whole source.
pub(crate) fn parse(source: &str) -> Result<LocatedPage, ContractError> {
    let lines = split_lines(source)?;
    let mut parser = Parser { lines, index: 0 };
    parser.parse_page()
}

struct Parser {
    lines: Vec<Line>,
    index: usize,
}

impl Parser {
    fn parse_page(&mut self) -> Result<LocatedPage, ContractError> {
        let header = self.expect_header()?;
        let objects = self.parse_objects()?;
        let sections = self.parse_sections()?;
        if let Some(line) = self.peek() {
            return Err(syntax(
                line,
                line.text_span,
                "unexpected text after the last section",
            ));
        }
        let (end_line, end_span) = self.end_position();
        Ok(LocatedPage {
            objects,
            sections,
            header_line: header.number,
            header_end: header.text_span,
            end_line,
            end_span,
        })
    }

    /// Returns the line and empty span at which the source ends.
    fn end_position(&self) -> (u32, Span) {
        self.lines.last().map_or_else(
            || (1, Span::ordered(0, 0)),
            |last| {
                (
                    last.number,
                    Span::ordered(last.text_span.end(), last.text_span.end()),
                )
            },
        )
    }

    fn expect_header(&mut self) -> Result<Line, ContractError> {
        let Some(line) = self.peek() else {
            return Err(no_assertions(1, Span::ordered(0, 0), "an @objects header"));
        };
        if line.indent != 0 || line.text != OBJECT_HEADER {
            return Err(syntax(line, line.text_span, "expected an @objects header"));
        }
        let header = line.clone();
        self.index += 1;
        Ok(header)
    }

    fn parse_objects(&mut self) -> Result<Vec<LocatedObject>, ContractError> {
        let mut objects = Vec::new();
        while let Some(line) = self.peek().filter(|line| line.indent == 4) {
            if is_section_header(line) || is_nested_section(line) {
                break;
            }
            let object = parse_object(line)?;
            objects.push(object);
            self.index += 1;
        }
        Ok(objects)
    }

    fn parse_sections(&mut self) -> Result<Vec<LocatedSection>, ContractError> {
        let mut sections = Vec::new();
        while let Some(line) = self.peek() {
            if is_nested_section(line) {
                return Err(super::ContractError::UnsupportedFeature {
                    line: line.number,
                    span: line.text_span,
                    feature: "nested sections".to_owned(),
                });
            }
            if !is_section_header(line) {
                return Err(syntax(line, line.text_span, "expected a section header"));
            }
            let section = self.parse_section()?;
            sections.push(section);
        }
        Ok(sections)
    }

    fn parse_section(&mut self) -> Result<LocatedSection, ContractError> {
        let header = self.advance("a section header")?;
        let (name, span) = section_name(&header)?;
        let mut blocks = Vec::new();
        while let Some(line) = self.peek().filter(|line| line.indent != 0) {
            if is_nested_section(line) {
                return Err(ContractError::UnsupportedFeature {
                    line: line.number,
                    span: line.text_span,
                    feature: "nested sections".to_owned(),
                });
            }
            if line.indent != 4 {
                return Err(indentation_error(line));
            }
            let block = self.parse_block()?;
            blocks.push(block);
        }
        Ok(LocatedSection {
            name,
            span,
            line: header.number,
            blocks,
        })
    }

    fn parse_block(&mut self) -> Result<LocatedBlock, ContractError> {
        let line = self.advance("an object block")?;
        let (name, name_span) = block_name(&line)?;
        let mut predicates = Vec::new();
        while let Some(predicate) = self.peek().filter(|candidate| candidate.indent == 8) {
            predicates.push(LocatedPredicate {
                text: predicate.text.clone(),
                span: predicate.text_span,
                line: predicate.number,
            });
            self.index += 1;
        }
        Ok(LocatedBlock {
            name,
            name_span,
            line: line.number,
            predicates,
        })
    }

    fn advance(&mut self, expectation: &str) -> Result<Line, ContractError> {
        let Some(line) = self.lines.get(self.index).cloned() else {
            let end = self.lines.last().map_or(0, |last| last.text_span.end());
            let number = self.lines.last().map_or(1, |last| last.number);
            return Err(no_assertions(number, Span::ordered(end, end), expectation));
        };
        self.index += 1;
        if line.text.is_empty() {
            return Err(syntax(&line, line.text_span, expectation));
        }
        Ok(line)
    }

    fn peek(&self) -> Option<&Line> { self.lines.get(self.index) }
}

fn indentation_error(line: &Line) -> ContractError {
    syntax(line, line.text_span, "inconsistent indentation")
}

fn is_section_header(line: &Line) -> bool {
    line.indent == 0 && line.text.starts_with('=') && line.text.ends_with('=')
}

fn is_nested_section(line: &Line) -> bool {
    line.indent > 0 && line.text.starts_with('=') && line.text.ends_with('=')
}

fn section_name(line: &Line) -> Result<(String, Span), ContractError> {
    let inner = line
        .text
        .strip_prefix('=')
        .and_then(|rest| rest.strip_suffix('='))
        .ok_or_else(|| syntax(line, line.text_span, "malformed section header"))?;
    let name = inner.trim().to_owned();
    if name.is_empty() {
        return Err(syntax(
            line,
            line.text_span,
            "a section name cannot be empty",
        ));
    }
    Ok((name, line.text_span))
}

fn block_name(line: &Line) -> Result<(String, Span), ContractError> {
    let without_colon = line.text.strip_suffix(':').ok_or_else(|| {
        syntax(
            line,
            line.text_span,
            "expected an object block ending in ':'",
        )
    })?;
    let name = without_colon.trim().to_owned();
    if name.is_empty() || name.split_whitespace().count() != 1 {
        return Err(syntax(
            line,
            line.text_span,
            "an object block needs one name",
        ));
    }
    validate_object_name(&name, line.number, line.text_span)?;
    Ok((name, line.text_span))
}

fn parse_object(line: &Line) -> Result<LocatedObject, ContractError> {
    let name_end = find_space(&line.text, 0).ok_or_else(|| {
        syntax(
            line,
            line.text_span,
            "an object declaration needs a locator",
        )
    })?;
    let name = line.text.get(..name_end).unwrap_or("").to_owned();
    let rest_start = skip_spaces(&line.text, name_end);
    let rest = line.text.get(rest_start..).unwrap_or("");
    let type_end = find_space(rest, 0).ok_or_else(|| {
        syntax(
            line,
            line.text_span,
            "an object declaration needs a locator type",
        )
    })?;
    let locator_type = rest.get(..type_end).unwrap_or("").to_owned();
    let selector_start = skip_spaces(rest, type_end);
    let selector = rest.get(selector_start..).unwrap_or("").to_owned();
    if name.is_empty() || locator_type.is_empty() {
        return Err(syntax(
            line,
            line.text_span,
            "incomplete object declaration",
        ));
    }
    if selector.is_empty() {
        return Err(syntax(
            line,
            line.text_span,
            "the object declaration has no selector",
        ));
    }
    let base = line.text_span.start();
    let name_span = Span::ordered(base, base + name_end);
    validate_object_name(&name, line.number, name_span)?;
    let selector_span = Span::ordered(base + rest_start + selector_start, line.text_span.end());
    Ok(LocatedObject {
        name,
        name_span,
        locator_type,
        selector,
        selector_span,
        line: line.number,
    })
}

fn find_space(text: &str, from: usize) -> Option<usize> {
    text.get(from..)?
        .find(char::is_whitespace)
        .map(|index| index + from)
}

fn skip_spaces(text: &str, from: usize) -> usize {
    let Some(rest) = text.get(from..) else {
        return from;
    };
    from + (rest.len() - rest.trim_start_matches(char::is_whitespace).len())
}

fn syntax(line: &Line, span: Span, message: impl Into<String>) -> ContractError {
    ContractError::Syntax {
        line: line.number,
        span,
        message: message.into(),
    }
}

fn split_lines(source: &str) -> Result<Vec<Line>, ContractError> {
    let mut lines = Vec::new();
    let mut offset = 0;
    for (number, raw) in (1u32..).zip(source.split_inclusive('\n')) {
        let content = strip_line_ending(raw);
        let span = Span::ordered(offset, offset + content.len());
        let indent = indentation(content, span, number)?;
        let sliced = content.get(indent..).unwrap_or("");
        let text = sliced.trim_end();
        if !text.is_empty() {
            let text_span =
                Span::ordered(span.start() + indent, span.start() + indent + text.len());
            lines.push(Line {
                number,
                text: text.to_owned(),
                text_span,
                indent,
            });
        }
        offset += raw.len();
    }
    Ok(lines)
}

fn strip_line_ending(line: &str) -> &str {
    let without_newline = line.strip_suffix('\n').unwrap_or(line);
    without_newline
        .strip_suffix('\r')
        .unwrap_or(without_newline)
}

fn indentation(content: &str, span: Span, number: u32) -> Result<usize, ContractError> {
    let indent = content.len() - content.trim_start_matches(' ').len();
    if content.as_bytes().get(indent) == Some(&b'\t') {
        return Err(ContractError::Syntax {
            line: number,
            span: Span::ordered(span.start() + indent, span.end()),
            message: "tabs are not admitted for indentation".to_owned(),
        });
    }
    Ok(indent)
}

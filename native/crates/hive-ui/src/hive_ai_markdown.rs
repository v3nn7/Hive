// SPDX-License-Identifier: MPL-2.0
//! Lightweight Markdown renderer for the Hive AI panel, built on `pulldown-cmark`.
//!
//! Renders headings, paragraphs with inline emphasis/strikethrough/code/links,
//! ordered and unordered lists (including task list items), blockquotes, rules,
//! and fenced/indented code blocks with a working clipboard **Copy** button.

use std::ops::Range;

use gpui::{
    AnyElement, ClipboardItem, FontStyle, FontWeight, HighlightStyle, InteractiveElement,
    IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, StyledText,
    div, px, rgb,
};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::hive_diff_syntax::{syntax_color, tokenize_diff_line};
use crate::hive_text_selection::{HiveChatSelection, selectable_styled};
use crate::hive_theme::{
    AMBER, AMBER_BRIGHT, BG_CARD, BG_EDITOR, BG_HOVER, BORDER, GREEN, TEXT_DIM, TEXT_MUTED,
    TEXT_PRIMARY,
};

/// Parsed markdown block used internally before turning into GPUI elements.
#[derive(Debug, Clone, PartialEq)]
pub enum MdBlock {
    Heading { level: u8, inline: MdInline },
    Paragraph(MdInline),
    CodeBlock { language: String, code: String },
    List { ordered_start: Option<u64>, items: Vec<MdListItem> },
    Blockquote(Vec<MdBlock>),
    Rule,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MdListItem {
    pub task: Option<bool>,
    pub blocks: Vec<MdBlock>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MdInline {
    pub text: String,
    pub spans: Vec<MdSpan>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MdSpan {
    pub range: Range<usize>,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub is_link: bool,
}

impl MdInline {
    fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn push_text(&mut self, s: &str, style: &InlineState) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        let end = self.text.len();
        if style.has_style() {
            self.spans.push(MdSpan {
                range: start..end,
                bold: style.bold > 0,
                italic: style.italic > 0,
                strike: style.strike > 0,
                code: false,
                is_link: style.link > 0,
            });
        }
    }

    fn push_code(&mut self, s: &str, style: &InlineState) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        let end = self.text.len();
        self.spans.push(MdSpan {
            range: start..end,
            bold: style.bold > 0,
            italic: style.italic > 0,
            strike: style.strike > 0,
            code: true,
            is_link: style.link > 0,
        });
    }
}

#[derive(Default)]
struct InlineState {
    bold: usize,
    italic: usize,
    strike: usize,
    link: usize,
}

impl InlineState {
    fn has_style(&self) -> bool {
        self.bold > 0 || self.italic > 0 || self.strike > 0 || self.link > 0
    }
}

/// Parses markdown text into a sequence of [`MdBlock`]s.
pub fn parse_markdown(input: &str) -> Vec<MdBlock> {
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let parser = Parser::new_ext(input, options);

    let mut root: Vec<MdBlock> = Vec::new();
    let mut stack: Vec<Container> = Vec::new();
    let mut inline = MdInline::default();
    let mut inline_state = InlineState::default();
    let mut in_paragraph = false;
    let mut in_heading: Option<u8> = None;
    let mut in_code: Option<(String, String)> = None;

    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);
                in_heading = Some(heading_number(level));
                inline = MdInline::default();
                inline_state = InlineState::default();
            }
            Event::End(TagEnd::Heading(_)) => {
                let level = in_heading.take().unwrap_or(1);
                let finished = std::mem::take(&mut inline);
                if !finished.is_empty() {
                    push_block(&mut root, &mut stack, MdBlock::Heading { level, inline: finished });
                }
                inline_state = InlineState::default();
            }
            Event::Start(Tag::Paragraph) => {
                flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);
                in_paragraph = true;
                inline = MdInline::default();
                inline_state = InlineState::default();
            }
            Event::End(TagEnd::Paragraph) => {
                in_paragraph = false;
                let finished = std::mem::take(&mut inline);
                if !finished.is_empty() {
                    push_block(&mut root, &mut stack, MdBlock::Paragraph(finished));
                }
                inline_state = InlineState::default();
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                in_code = Some((lang, String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((language, mut code)) = in_code.take() {
                    if code.ends_with('\n') {
                        code.pop();
                    }
                    push_block(&mut root, &mut stack, MdBlock::CodeBlock { language, code });
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);
                stack.push(Container::Blockquote(Vec::new()));
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);
                if let Some(Container::Blockquote(blocks)) = stack.pop() {
                    push_block(&mut root, &mut stack, MdBlock::Blockquote(blocks));
                }
            }
            Event::Start(Tag::List(start)) => {
                flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);
                stack.push(Container::List { ordered_start: start, items: Vec::new() });
            }
            Event::End(TagEnd::List(_)) => {
                flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);
                if let Some(Container::List { ordered_start, items }) = stack.pop() {
                    push_block(&mut root, &mut stack, MdBlock::List { ordered_start, items });
                }
            }
            Event::Start(Tag::Item) => {
                flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);
                stack.push(Container::Item { task: None, blocks: Vec::new() });
            }
            Event::End(TagEnd::Item) => {
                flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);
                if let Some(Container::Item { task, blocks }) = stack.pop() {
                    if let Some(Container::List { items, .. }) = stack.last_mut() {
                        items.push(MdListItem { task, blocks });
                    } else {
                        for block in blocks {
                            push_block(&mut root, &mut stack, block);
                        }
                    }
                }
            }
            Event::TaskListMarker(checked) => {
                if let Some(Container::Item { task, .. }) = stack.iter_mut().rev().find(|c| matches!(c, Container::Item { .. })) {
                    *task = Some(checked);
                }
            }
            Event::Rule => {
                flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);
                push_block(&mut root, &mut stack, MdBlock::Rule);
            }
            Event::Start(Tag::Strong) => inline_state.bold += 1,
            Event::End(TagEnd::Strong) => inline_state.bold = inline_state.bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => inline_state.italic += 1,
            Event::End(TagEnd::Emphasis) => inline_state.italic = inline_state.italic.saturating_sub(1),
            Event::Start(Tag::Strikethrough) => inline_state.strike += 1,
            Event::End(TagEnd::Strikethrough) => inline_state.strike = inline_state.strike.saturating_sub(1),
            Event::Start(Tag::Link { .. }) => inline_state.link += 1,
            Event::End(TagEnd::Link) => inline_state.link = inline_state.link.saturating_sub(1),
            Event::Text(text) => {
                if let Some((_, code)) = in_code.as_mut() {
                    code.push_str(&text);
                } else {
                    ensure_inline_open(&mut in_paragraph, in_heading);
                    inline.push_text(&text, &inline_state);
                }
            }
            Event::Code(code) => {
                if let Some((_, buf)) = in_code.as_mut() {
                    buf.push_str(&code);
                } else {
                    ensure_inline_open(&mut in_paragraph, in_heading);
                    inline.push_code(&code, &inline_state);
                }
            }
            Event::SoftBreak => {
                if let Some((_, buf)) = in_code.as_mut() {
                    buf.push('\n');
                } else if !inline.is_empty() {
                    inline.push_text(" ", &inline_state);
                }
            }
            Event::HardBreak => {
                if let Some((_, buf)) = in_code.as_mut() {
                    buf.push('\n');
                } else {
                    inline.push_text("\n", &inline_state);
                }
            }
            _ => {}
        }
    }

    // Handle unclosed blocks gracefully during live streaming!
    if let Some((language, mut code)) = in_code.take() {
        if code.ends_with('\n') {
            code.pop();
        }
        push_block(&mut root, &mut stack, MdBlock::CodeBlock { language, code });
    }
    flush_inline_if_needed(&mut root, &mut stack, &mut inline, &mut in_paragraph, &mut in_heading);

    while let Some(container) = stack.pop() {
        match container {
            Container::Blockquote(blocks) => {
                if !blocks.is_empty() {
                    push_block(&mut root, &mut stack, MdBlock::Blockquote(blocks));
                }
            }
            Container::Item { task, blocks } => {
                if let Some(Container::List { items, .. }) = stack.last_mut() {
                    items.push(MdListItem { task, blocks });
                } else {
                    for b in blocks {
                        push_block(&mut root, &mut stack, b);
                    }
                }
            }
            Container::List { ordered_start, items } => {
                if !items.is_empty() {
                    push_block(&mut root, &mut stack, MdBlock::List { ordered_start, items });
                }
            }
        }
    }

    root
}

enum Container {
    Blockquote(Vec<MdBlock>),
    List { ordered_start: Option<u64>, items: Vec<MdListItem> },
    Item { task: Option<bool>, blocks: Vec<MdBlock> },
}

fn ensure_inline_open(in_paragraph: &mut bool, in_heading: Option<u8>) {
    if in_heading.is_none() && !*in_paragraph {
        *in_paragraph = true;
    }
}

fn flush_inline_if_needed(
    root: &mut Vec<MdBlock>,
    stack: &mut [Container],
    inline: &mut MdInline,
    in_paragraph: &mut bool,
    in_heading: &mut Option<u8>,
) {
    if let Some(level) = in_heading.take() {
        let finished = std::mem::take(inline);
        if !finished.is_empty() {
            push_block(root, stack, MdBlock::Heading { level, inline: finished });
        }
        *in_paragraph = false;
    } else if *in_paragraph {
        *in_paragraph = false;
        let finished = std::mem::take(inline);
        if !finished.is_empty() {
            push_block(root, stack, MdBlock::Paragraph(finished));
        }
    } else if !inline.is_empty() {
        let finished = std::mem::take(inline);
        push_block(root, stack, MdBlock::Paragraph(finished));
    }
}

fn push_block(root: &mut Vec<MdBlock>, stack: &mut [Container], block: MdBlock) {
    match stack.last_mut() {
        Some(Container::Blockquote(blocks)) => blocks.push(block),
        Some(Container::Item { blocks, .. }) => blocks.push(block),
        Some(Container::List { items, .. }) => {
            if let Some(last) = items.last_mut() {
                last.blocks.push(block);
            } else {
                items.push(MdListItem { task: None, blocks: vec![block] });
            }
        }
        None => root.push(block),
    }
}

fn heading_number(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Renders a Markdown string into a vertical GPUI element tree.
///
/// `id_prefix` uniquely identifies clickable elements (such as code block Copy buttons)
/// within the panel so multiple messages never collide on element IDs.
pub fn render_markdown(markdown: &str, id_prefix: &str) -> AnyElement {
    let selection = HiveChatSelection::default();
    selection.begin();
    render_markdown_selectable(markdown, id_prefix, &selection)
}

/// Renders Markdown with text registered in the shared chat selection.
pub fn render_markdown_selectable(
    markdown: &str,
    id_prefix: &str,
    selection: &HiveChatSelection,
) -> AnyElement {
    let blocks = parse_markdown(markdown);
    let mut code_index = 0usize;
    render_blocks(&blocks, id_prefix, &mut code_index, 0, selection).into_any_element()
}

fn render_blocks(
    blocks: &[MdBlock],
    id_prefix: &str,
    code_index: &mut usize,
    depth: usize,
    selection: &HiveChatSelection,
) -> impl IntoElement {
    let mut container = div().w_full().flex().flex_col().gap(px(6.));
    for block in blocks {
        let el = match block {
            MdBlock::Heading { level, inline } => render_heading(*level, inline, selection),
            MdBlock::Paragraph(inline) => render_paragraph(inline, selection),
            MdBlock::CodeBlock { language, code } => {
                let idx = *code_index;
                *code_index += 1;
                render_code_block(language, code, id_prefix, idx, selection)
            }
            MdBlock::List { ordered_start, items } => {
                render_list(*ordered_start, items, id_prefix, code_index, depth, selection)
            }
            MdBlock::Blockquote(inner) => div()
                .w_full()
                .pl(px(10.))
                .py(px(2.))
                .border_l_2()
                .border_color(rgb(AMBER))
                .text_color(rgb(TEXT_MUTED))
                .child(render_blocks(inner, id_prefix, code_index, depth + 1, selection))
                .into_any_element(),
            MdBlock::Rule => div()
                .w_full()
                .h(px(1.))
                .my(px(4.))
                .bg(rgb(BORDER))
                .into_any_element(),
        };
        container = container.child(el);
    }
    container
}

fn render_heading(level: u8, inline: &MdInline, selection: &HiveChatSelection) -> AnyElement {
    let (size, weight) = match level {
        1 => (16., FontWeight::BOLD),
        2 => (14.5, FontWeight::BOLD),
        3 => (13.5, FontWeight::SEMIBOLD),
        _ => (12.5, FontWeight::SEMIBOLD),
    };
    let styled = styled_inline(inline, Some(weight));
    div()
        .w_full()
        .pt(px(if level <= 2 { 4. } else { 2. }))
        .text_size(px(size))
        .line_height(px(size + 5.))
        .text_color(rgb(TEXT_PRIMARY))
        .font_weight(weight)
        .child(selectable_styled(
            selection,
            SharedString::from(inline.text.clone()),
            styled,
            "\n\n",
        ))
        .into_any_element()
}

fn render_paragraph(inline: &MdInline, selection: &HiveChatSelection) -> AnyElement {
    div()
        .w_full()
        .text_size(px(12.5))
        .line_height(px(18.5))
        .text_color(rgb(TEXT_PRIMARY))
        .child(selectable_styled(
            selection,
            SharedString::from(inline.text.clone()),
            styled_inline(inline, None),
            "\n\n",
        ))
        .into_any_element()
}

fn render_list(
    ordered_start: Option<u64>,
    items: &[MdListItem],
    id_prefix: &str,
    code_index: &mut usize,
    depth: usize,
    selection: &HiveChatSelection,
) -> AnyElement {
    let mut list_el = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(4.))
        .pl(px(if depth == 0 { 4. } else { 10. }));

    for (i, item) in items.iter().enumerate() {
        let marker = if let Some(checked) = item.task {
            if checked { "[x]".to_string() } else { "[ ]".to_string() }
        } else if let Some(start) = ordered_start {
            format!("{}.", start + i as u64)
        } else {
            "•".to_string()
        };

        let marker_color = match item.task {
            Some(true) => GREEN,
            Some(false) => TEXT_DIM,
            None => AMBER,
        };

        let row = div()
            .w_full()
            .flex()
            .flex_row()
            .items_start()
            .gap(px(6.))
            .child(
                div()
                    .flex_none()
                    .min_w(px(if ordered_start.is_some() || item.task.is_some() { 18. } else { 10. }))
                    .text_size(px(12.))
                    .line_height(px(18.5))
                    .text_color(rgb(marker_color))
                    .child(marker),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(render_blocks(&item.blocks, id_prefix, code_index, depth + 1, selection)),
            );

        list_el = list_el.child(row);
    }

    list_el.into_any_element()
}

fn render_code_block(
    language: &str,
    code: &str,
    id_prefix: &str,
    idx: usize,
    selection: &HiveChatSelection,
) -> AnyElement {
    let lang_label = if language.is_empty() {
        "text".to_string()
    } else {
        language.to_string()
    };
    let code_for_copy = code.to_string();
    let copy_id = SharedString::from(format!("{id_prefix}-copy-{idx}"));

    let header = div()
        .w_full()
        .px(px(10.))
        .py(px(4.))
        .bg(rgb(BG_CARD))
        .border_b_1()
        .border_color(rgb(BORDER))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(TEXT_MUTED))
                .child(lang_label),
        )
        .child(
            div()
                .id(copy_id)
                .px(px(7.))
                .py(px(2.))
                .rounded(px(4.))
                .border_1()
                .border_color(rgb(BORDER))
                .text_size(px(10.5))
                .text_color(rgb(TEXT_PRIMARY))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(BG_HOVER)).border_color(rgb(AMBER)))
                .on_click(move |_event, _window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code_for_copy.clone()));
                })
                .child("Copy"),
        );

    let body = div()
        .w_full()
        .p(px(10.))
        .text_size(px(11.5))
        .line_height(px(16.5))
        .text_color(rgb(TEXT_PRIMARY))
        .overflow_x_hidden()
        .child(selectable_styled(
            selection,
            SharedString::from(code.to_string()),
            highlighted_code_block(language, code),
            "\n\n",
        ));

    div()
        .w_full()
        .my(px(2.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(BG_EDITOR))
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(header)
        .child(body)
        .into_any_element()
}

fn highlighted_code_block(language: &str, code: &str) -> StyledText {
    let file_path = match language.to_ascii_lowercase().as_str() {
        "rust" | "rs" => "snippet.rs",
        "typescript" | "ts" | "tsx" => "snippet.ts",
        "javascript" | "js" | "jsx" => "snippet.js",
        "python" | "py" => "snippet.py",
        "json" | "jsonc" => "snippet.json",
        "sh" | "bash" | "shell" | "zsh" => "snippet.sh",
        "md" | "markdown" => "snippet.md",
        "diff" | "patch" => "snippet.rs",
        _ => "snippet.txt",
    };
    let mut highlights = Vec::new();
    let mut line_offset = 0;
    for line in code.split_inclusive('\n') {
        let content = line.strip_suffix('\n').unwrap_or(line);
        let content = content.strip_suffix('\r').unwrap_or(content);
        let mut token_offset = line_offset;
        for token in tokenize_diff_line(content, file_path) {
            let start = token_offset;
            token_offset += token.text.len();
            let mut style = HighlightStyle::default();
            style.color = Some(rgb(syntax_color(token.kind)).into());
            highlights.push((start..token_offset, style));
        }
        line_offset += line.len();
    }
    StyledText::new(SharedString::from(code.to_string())).with_highlights(highlights)
}

fn styled_inline(inline: &MdInline, base_weight: Option<FontWeight>) -> StyledText {
    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::with_capacity(inline.spans.len());
    for span in &inline.spans {
        let mut style = HighlightStyle::default();
        if span.bold {
            style.font_weight = Some(FontWeight::BOLD);
        } else if let Some(w) = base_weight {
            style.font_weight = Some(w);
        }
        if span.italic {
            style.font_style = Some(FontStyle::Italic);
        }
        if span.strike {
            style.strikethrough = Some(gpui::StrikethroughStyle {
                thickness: px(1.),
                color: Some(rgb(TEXT_MUTED).into()),
            });
        }
        if span.code {
            style.color = Some(rgb(AMBER_BRIGHT).into());
            style.background_color = Some(rgb(BG_CARD).into());
        } else if span.is_link {
            style.color = Some(rgb(AMBER_BRIGHT).into());
        }
        if style != HighlightStyle::default() {
            highlights.push((span.range.clone(), style));
        }
    }
    StyledText::new(SharedString::from(inline.text.clone())).with_highlights(highlights)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_paragraphs_and_inline_styles() {
        let md = "# Title\n\nHello **bold** and *italic* and `code`.";
        let blocks = parse_markdown(md);
        assert_eq!(blocks.len(), 2);
        assert!(matches!(&blocks[0], MdBlock::Heading { level: 1, inline } if inline.text == "Title"));
        if let MdBlock::Paragraph(inline) = &blocks[1] {
            assert_eq!(inline.text, "Hello bold and italic and code.");
            assert!(inline.spans.iter().any(|s| s.bold && &inline.text[s.range.clone()] == "bold"));
            assert!(inline.spans.iter().any(|s| s.italic && &inline.text[s.range.clone()] == "italic"));
            assert!(inline.spans.iter().any(|s| s.code && &inline.text[s.range.clone()] == "code"));
        } else {
            panic!("expected paragraph");
        }
    }

    #[test]
    fn parses_fenced_code_block_and_unclosed_streaming_fence() {
        let md = "```rust\nfn main() {}\n```";
        let blocks = parse_markdown(md);
        assert_eq!(
            blocks,
            vec![MdBlock::CodeBlock {
                language: "rust".into(),
                code: "fn main() {}".into(),
            }]
        );

        let streaming = "Here:\n```ts\nconst x = 1;";
        let sblocks = parse_markdown(streaming);
        assert_eq!(sblocks.len(), 2);
        assert!(matches!(
            &sblocks[1],
            MdBlock::CodeBlock { language, code } if language == "ts" && code == "const x = 1;"
        ));
    }

    #[test]
    fn parses_lists_and_task_items() {
        let md = "- [x] Done\n- [ ] Todo\n\n3. Third";
        let blocks = parse_markdown(md);
        assert_eq!(blocks.len(), 2);
        assert!(matches!(
            &blocks[0],
            MdBlock::List { ordered_start: None, items } if items.len() == 2 && items[0].task == Some(true) && items[1].task == Some(false)
        ));
        assert!(matches!(
            &blocks[1],
            MdBlock::List { ordered_start: Some(3), items } if items.len() == 1
        ));
    }
}

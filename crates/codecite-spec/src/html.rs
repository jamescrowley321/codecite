//! Renders a parsed HTML page as plain-text lines and finds its headings,
//! in one walk over the HTML tree: a spec page by its layout's section
//! markup, any other page at its `<h1>` to `<h6>` tags.

use std::collections::{HashMap, HashSet};

use ego_tree::NodeId;
use ego_tree::iter::Edge;
use scraper::{CaseSensitivity, ElementRef, Html, Node, Selector};

use crate::SpecFormat;
use codecite_core::Slugs;

/// The page as lines, and every heading and numbered list item in it in
/// document order.
pub struct Rendered {
    /// Lines without line endings. Blank lines are empty strings, and two
    /// never follow each other.
    pub lines: Vec<String>,
    /// Every heading in document order.
    pub headings: Vec<Heading>,
    /// The items of each numbered `<ol>` that is not inside another list.
    /// An older RFC's steps are plain text, so it has none.
    pub items: Vec<Item>,
}

/// An item of a numbered list: a step, if it falls inside a section.
pub struct Item {
    /// The number written before the item: its list's `start` plus its
    /// position.
    pub number: u64,
    /// The item's first line in [`Rendered::lines`], counting from 0. It
    /// may be blank when the item starts with a paragraph.
    pub start: usize,
    /// The line after the item's last.
    pub end: usize,
}

/// A heading: the start of a section, or of an unnumbered part such as
/// the table of contents, which ends the section before it.
pub struct Heading {
    /// The heading's line in [`Rendered::lines`], counting from 0.
    pub line: usize,
    /// The number, title and anchor, for a numbered section.
    pub numbered: Option<Numbered>,
}

/// What a numbered section's heading says. A generic page's heading has
/// an empty number.
pub struct Numbered {
    /// The section number: `4.3`, `A.1`.
    pub number: String,
    /// The heading text after the number.
    pub title: String,
    /// The section's anchor, without the `#`.
    pub anchor: String,
}

/// Which headings [`render`] looks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// A spec page: its layout's numbered section headings, and for an
    /// older RFC its plain headings, with page footers dropped.
    Spec(SpecFormat),
    /// Any other page: every `<h1>` to `<h6>`, outside `<nav>`, with no
    /// number.
    Generic,
}

/// Which layout the page uses, from the markup each one puts around its
/// section numbers.
pub fn detect(html: &Html) -> Option<SpecFormat> {
    let has = |css: &str| {
        let selector = Selector::parse(css).expect("a valid selector");
        html.select(&selector).next().is_some()
    };
    if has("section > :is(h1, h2, h3, h4, h5, h6) > a.section-number") {
        Some(SpecFormat::RfcV3)
    } else if has("a[name^=\"rfc.section.\"]")
        || has(":is(h1, h2, h3, h4, h5, h6)[id^=\"rfc.section.\"]")
    {
        Some(SpecFormat::OpenId)
    } else if has("pre span a.selflink") {
        Some(SpecFormat::RfcText)
    } else {
        None
    }
}

/// Walks the tree once, writing text and recording headings as they come.
///
/// `traverse` yields an `Open` edge when the walk enters a node and a
/// `Close` edge when it leaves, so this needs no recursion and a deeply
/// nested page can't overflow the stack.
pub fn render(html: &Html, layout: Layout) -> Rendered {
    let spec = matches!(layout, Layout::Spec(_));
    let references = reference_anchors(html, layout);
    // The latest tooltip link looked at, and whether it is one to the
    // bibliography: read once for all its spans.
    let mut tooltip_link: Option<(NodeId, bool)> = None;
    let mut out = Writer::default();
    let mut headings: Vec<Heading> = Vec::new();
    let mut lists: Vec<List> = Vec::new();
    let mut items = Items::default();
    let mut pre_depth = 0usize;
    let mut skipping: Option<NodeId> = None;
    let mut slugs = Slugs::default();
    // The line the latest heading is on: its last line so far.
    let mut heading_end: Option<usize> = None;

    for edge in html.tree.root().traverse() {
        match edge {
            Edge::Open(node) => {
                if skipping.is_some() {
                    continue;
                }
                match node.value() {
                    Node::Text(text) if pre_depth > 0 => out.pre_text(text),
                    Node::Text(text) => out.text(text),
                    Node::Element(_) => {
                        let el = ElementRef::wrap(node).expect("an element node");
                        if is_skipped(layout, el)
                            || is_reference_tooltip(el, references.as_ref(), &mut tooltip_link)
                        {
                            skipping = Some(node.id());
                            continue;
                        }
                        open(el, &mut out, &mut lists, &mut items, &mut pre_depth, spec);
                        if let Some(numbered) = heading(layout, el, &mut slugs) {
                            let line = out.next_line();
                            let wraps = heading_end.is_some_and(|end| end + 1 == line)
                                && numbered.is_none()
                                && is_wrapped_heading(layout, el, &out);
                            match headings.last_mut().and_then(|h| h.numbered.as_mut()) {
                                Some(above) if wraps => {
                                    let rest = collapse(&el.text().collect::<String>());
                                    if !rest.is_empty() {
                                        // A line broken at a hyphen is one word.
                                        let hyphenated = above.title.ends_with('-')
                                            && above
                                                .title
                                                .chars()
                                                .nth_back(1)
                                                .is_some_and(char::is_alphanumeric);
                                        if !hyphenated {
                                            above.title.push(' ');
                                        }
                                        above.title.push_str(&rest);
                                    }
                                }
                                _ => headings.push(Heading { line, numbered }),
                            }
                            heading_end = Some(line);
                        }
                    }
                    _ => {}
                }
            }
            Edge::Close(node) => {
                if skipping == Some(node.id()) {
                    skipping = None;
                } else if skipping.is_none()
                    && let Some(el) = ElementRef::wrap(node)
                {
                    close(el, &mut out, &mut lists, &mut items, &mut pre_depth, spec);
                }
            }
        }
    }
    let mut lines = out.finish();
    if layout == Layout::Spec(SpecFormat::RfcText) {
        lines = drop_page_footers(lines, &mut headings);
        add_plain_headings(&lines, &mut headings);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    Rendered {
        lines,
        headings,
        items: items.done,
    }
}

/// Elements whose text is not part of the page: page furniture, scripts,
/// and the links each spec layout adds beside its paragraphs and headings.
/// A generic page also drops its `<nav>`, whose links repeat the site's
/// menu on every page.
fn is_skipped(layout: Layout, el: ElementRef) -> bool {
    let e = el.value();
    let class = |name| e.has_class(name, CaseSensitivity::AsciiCaseInsensitive);
    match e.name() {
        "head" | "script" | "style" | "noscript" | "template" => true,
        "nav" => layout == Layout::Generic,
        // The ¶ after each paragraph of an xml2rfc v3 page.
        "a" => class("pilcrow"),
        // The "TOC" link box before each heading of an OpenID page.
        "table" => class("TOCbug"),
        // The page header and footer at each page break of an older RFC.
        "span" => class("grey"),
        _ => false,
    }
}

/// The anchors of an OpenID page's bibliography entries: `RFC3629` for
/// `<td class="author-text"><a name="RFC3629">[RFC3629]</a></td>`. `None`
/// for another layout, which has no tooltips to drop.
fn reference_anchors(html: &Html, layout: Layout) -> Option<HashSet<String>> {
    if layout != Layout::Spec(SpecFormat::OpenId) {
        return None;
    }
    let selector = Selector::parse("td.author-text > a[name]").expect("a valid selector");
    Some(
        html.select(&selector)
            .filter_map(|a| a.value().attr("name"))
            .map(str::to_owned)
            .collect(),
    )
}

/// Whether `el` is part of the tooltip an OpenID page hangs on a link to a
/// bibliography entry, which a browser shows only on hover:
///
/// ```text
/// <a class='info' href='#RFC3629'>[RFC3629]<span> (</span><span
///   class='info'>Yergeau, F., “UTF-8, …,” November 2003.</span><span>)</span></a>
/// ```
///
/// The page reads `[RFC3629]`, so the text does too: the `span.info` and
/// the spans holding its parentheses go, and no other span. The link is one to
/// the bibliography when its `href` names an entry, or its own text is a
/// label in brackets, for a page cut off before its references. A link to
/// a section has the same markup around the section's title, which stays:
/// it is how the text names the section.
///
/// `seen` holds the verdict on the latest link, so a link with many spans
/// is read once.
fn is_reference_tooltip(
    el: ElementRef,
    references: Option<&HashSet<String>>,
    seen: &mut Option<(NodeId, bool)>,
) -> bool {
    let Some(references) = references else {
        return false;
    };
    if el.value().name() != "span" {
        return false;
    }
    // The entry, and the parentheses the page puts around it. Any other
    // span in the link is the page's own text.
    let entry = el
        .value()
        .has_class("info", CaseSensitivity::AsciiCaseInsensitive);
    let parenthesis = || {
        let mut texts = el.text();
        matches!(
            (texts.next().map(str::trim), texts.next()),
            (Some("(" | ")"), None)
        )
    };
    if !entry && !parenthesis() {
        return false;
    }
    let Some(link) = el.parent().and_then(ElementRef::wrap).filter(|a| {
        a.value().name() == "a"
            && a.value()
                .has_class("info", CaseSensitivity::AsciiCaseInsensitive)
    }) else {
        return false;
    };
    if let Some((id, verdict)) = *seen
        && id == link.id()
    {
        return verdict;
    }
    let named = link
        .value()
        .attr("href")
        .and_then(|href| href.strip_prefix('#'))
        .is_some_and(|anchor| references.contains(anchor));
    let label = || {
        link.children()
            .find_map(|child| child.value().as_text().map(|text| text.trim().to_owned()))
            .is_some_and(|text| text.starts_with('[') && text.ends_with(']'))
    };
    let verdict = named || label();
    *seen = Some((link.id(), verdict));
    verdict
}

/// How far a spec page's `<dd>` is indented past its `<dt>`, as an older
/// RFC hangs a definition under its term.
const DEFINITION_INDENT: usize = 4;

/// How many open `<dd>`s indent a line. Deeper ones stay at this depth, so
/// a page of nested definitions renders to text in proportion to its size.
const MAX_DEFINITION_DEPTH: usize = 8;

/// A list being written, for numbering its items.
enum List {
    /// `<ol>`: the next item's number and whether it is written as a letter.
    /// `start` is read as a `u32`, and the count is a `u64`, so adding one
    /// per item cannot overflow.
    Ordered { next: u64, letters: Option<u8> },
    /// `<ul>`.
    Unordered,
}

/// The numbered list items written so far, and the one being written.
#[derive(Default)]
struct Items {
    /// The open item's number and first line.
    open: Option<(u64, usize)>,
    done: Vec<Item>,
}

/// Whether an `<li>` opening or closing now is an item of a numbered list
/// that sits inside no other list: `lists` holds only its `<ol>`.
fn is_step_item(lists: &[List]) -> bool {
    matches!(lists, [List::Ordered { letters: None, .. }])
}

fn open(
    el: ElementRef,
    out: &mut Writer,
    lists: &mut Vec<List>,
    items: &mut Items,
    pre_depth: &mut usize,
    spec: bool,
) {
    let e = el.value();
    match e.name() {
        "pre" => {
            out.end_paragraph();
            *pre_depth += 1;
        }
        "ol" => {
            out.end_paragraph();
            let next = e
                .attr("start")
                .and_then(|s| s.parse::<u32>().ok())
                .map_or(1, u64::from);
            let letters = match e.attr("type") {
                Some("a") => Some(b'a'),
                Some("A") => Some(b'A'),
                _ => None,
            };
            lists.push(List::Ordered { next, letters });
        }
        "ul" => {
            out.end_paragraph();
            lists.push(List::Unordered);
        }
        "li" => {
            out.end_line();
            if is_step_item(lists)
                && let Some(List::Ordered { next, .. }) = lists.last()
            {
                items.open = Some((*next, out.next_line()));
            }
            match lists.last_mut() {
                Some(List::Ordered { next, letters }) => {
                    let label = match *letters {
                        Some(base) if (1..=26).contains(next) => {
                            char::from(base + (*next - 1) as u8).to_string()
                        }
                        _ => next.to_string(),
                    };
                    out.label = Some(format!("{label}. "));
                    *next += 1;
                }
                Some(List::Unordered) | None => out.label = Some("- ".to_owned()),
            }
        }
        "br" => out.break_line(pre_depth),
        "dt" => out.end_line(),
        "tr" => {
            out.end_line();
            out.cells = 0;
        }
        // A spec page's definition hangs under its term, so the two can
        // be told apart in the text: on the next line, even when the
        // definition starts with a `<p>`.
        "dd" => {
            out.end_line();
            if spec {
                out.definitions += 1;
                out.hanging = out.term_end == Some(out.next_line());
            }
        }
        // A spec page's table row keeps its cells apart by position: `sub
        // | string | Subject`, and `a |  | c` around an empty cell.
        "td" | "th" if spec => {
            if out.cells > 0 {
                out.cell_separator();
            }
            out.cells += 1;
        }
        "td" | "th" => out.text(" "),
        name if is_block(name) => out.end_paragraph(),
        _ => {}
    }
}

fn close(
    el: ElementRef,
    out: &mut Writer,
    lists: &mut Vec<List>,
    items: &mut Items,
    pre_depth: &mut usize,
    spec: bool,
) {
    match el.value().name() {
        "pre" => {
            *pre_depth = pre_depth.saturating_sub(1);
            out.end_paragraph();
        }
        "ol" | "ul" => {
            lists.pop();
            out.end_paragraph();
        }
        "li" => {
            // An item with no text never wrote its label; drop it here so
            // it can't land on the text after the list.
            out.label = None;
            out.end_line();
            if is_step_item(lists)
                && let Some((number, start)) = items.open.take()
            {
                items.done.push(Item {
                    number,
                    start,
                    end: out.next_line(),
                });
            }
        }
        "tr" => out.end_line(),
        "dt" => {
            let wrote = !out.line.trim().is_empty();
            out.end_line();
            out.term_end = wrote.then(|| out.next_line());
        }
        "dd" => {
            out.end_line();
            if spec {
                out.definitions = out.definitions.saturating_sub(1);
                out.hanging = false;
            }
        }
        name if is_block(name) => out.end_paragraph(),
        _ => {}
    }
}

/// Elements that start and end a paragraph.
fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "section"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "dl"
            | "table"
            | "blockquote"
            | "figure"
            | "figcaption"
            | "address"
            | "aside"
            | "nav"
            | "header"
            | "footer"
            | "hr"
            | "center"
    )
}

/// `Some` when `el` is a heading in this layout, holding its number, title
/// and anchor when it starts a numbered section. A generic heading has an
/// empty number, its anchor is its own `id`, its `<section>`'s, or else
/// its title's slug, and one with no text is not a heading.
fn heading(layout: Layout, el: ElementRef, slugs: &mut Slugs) -> Option<Option<Numbered>> {
    let e = el.value();
    let is_h = matches!(e.name(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6");
    let format = match layout {
        Layout::Generic if is_h => return generic_heading(el, slugs).map(Some),
        Layout::Generic => return None,
        Layout::Spec(format) => format,
    };
    match format {
        // <section id="section-4.3"><h3><a class="section-number">4.3. </a>
        //   <a class="section-name">Checking DPoP Proofs</a></h3>
        SpecFormat::RfcV3 if is_h => Some(rfc_v3_heading(el)),
        // <span class="h3"><a class="selflink" id="section-1.2">1.2</a>.  Protocol Flow</span>
        SpecFormat::RfcText
            if e.name() == "span"
                && ["h1", "h2", "h3", "h4", "h5", "h6"]
                    .iter()
                    .any(|h| e.has_class(h, CaseSensitivity::CaseSensitive)) =>
        {
            Some(rfc_text_heading(el))
        }
        // <a name="IDTokenValidation"></a><br /><hr />
        // <a name="rfc.section.3.1.3.7"></a><h3>3.1.3.7.&nbsp;ID Token Validation</h3>
        // or, as CIBA is published:
        // <h1 id="rfc.section.7.1"><a href="#rfc.section.7.1">7.1.</a>
        //   <a href="#auth_request" id="auth_request">Authentication Request</a></h1>
        SpecFormat::OpenId if is_h => Some(openid_heading(el)),
        _ => None,
    }
}

/// Whether the heading span `el`, about to be written on the line after a
/// heading span, goes on with that heading. An older RFC wraps a heading too
/// long for one line, and rfc-editor.org puts each line in its own span,
/// only the first with the section's link:
///
/// ```text
/// <span class="h3"><a class="selflink" id="section-4.5">4.5</a>.  Client Sends … to the</span>
/// <span class="h3">      Token Endpoint</span>
/// ```
///
/// A wrapped line is indented, to sit under the title's first word. An
/// unnumbered heading starts in the first column.
fn is_wrapped_heading(layout: Layout, el: ElementRef, out: &Writer) -> bool {
    let starts_line = out.line.trim().is_empty();
    let indented = !out.line.is_empty()
        || el
            .text()
            .next()
            .is_some_and(|text| text.starts_with([' ', '\u{a0}']));
    layout == Layout::Spec(SpecFormat::RfcText) && starts_line && indented
}

fn generic_heading(el: ElementRef, slugs: &mut Slugs) -> Option<Numbered> {
    let title = collapse(&el.text().collect::<String>());
    if title.is_empty() {
        return None;
    }
    let section_id = || {
        el.parent()
            .and_then(ElementRef::wrap)
            .filter(|p| p.value().name() == "section")
            .and_then(|p| p.value().id())
    };
    let anchor = match el.value().id().or_else(section_id) {
        Some(id) => id.to_owned(),
        None => slugs.slug(&title),
    };
    Some(Numbered {
        number: String::new(),
        title,
        anchor,
    })
}

fn rfc_v3_heading(el: ElementRef) -> Option<Numbered> {
    let section = el.parent().and_then(ElementRef::wrap)?;
    let anchor = section.value().id()?;
    let number = &rfc_v3_number(anchor)?;
    let child = |class| {
        el.child_elements()
            .find(|c| c.value().has_class(class, CaseSensitivity::CaseSensitive))
    };
    child("section-number")?;
    let title = match child("section-name") {
        Some(name) => collapse(&name.text().collect::<String>()),
        None => title_after(el, number),
    };
    Some(Numbered {
        number: number.clone(),
        title,
        anchor: anchor.to_owned(),
    })
}

/// The section number in an xml2rfc v3 anchor, as the heading writes it.
/// Besides `section-4.3` and `appendix-A.1`, earlier versions of the tool
/// wrote an appendix as `section-appendix.a` and what is under it as
/// `section-a.1`, as RFC 8693 and RFC 8705 are published: `A` and `A.1`.
fn rfc_v3_number(anchor: &str) -> Option<String> {
    if let Some(number) = section_number(anchor) {
        return Some(number.to_owned());
    }
    let rest = anchor.strip_prefix("section-")?;
    let rest = rest.strip_prefix("appendix.").unwrap_or(rest);
    let (letter, below) = rest.split_at(rest.find('.').unwrap_or(rest.len()));
    if letter.len() != 1 || !letter.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let number = format!("{}{below}", letter.to_ascii_uppercase());
    is_section_number(&number).then_some(number)
}

fn rfc_text_heading(el: ElementRef) -> Option<Numbered> {
    let link = el.child_elements().find(|c| {
        c.value()
            .has_class("selflink", CaseSensitivity::CaseSensitive)
    })?;
    let anchor = link.value().id()?;
    let number = section_number(anchor)?;
    Some(Numbered {
        number: number.to_owned(),
        title: title_after(el, number),
        anchor: anchor.to_owned(),
    })
}

fn openid_heading(el: ElementRef) -> Option<Numbered> {
    if let Some(id) = el.value().id() {
        return openid_id_heading(el, id);
    }
    let mut before = el.prev_siblings().filter_map(ElementRef::wrap);
    let marker = before.next()?;
    let number = marker.value().attr("name")?.strip_prefix("rfc.section.")?;
    if !is_section_number(number) {
        return None;
    }
    // The author's anchor sits before the <br /><hr /> that precedes the
    // TOC box and the rfc.section marker. Sections without one have only
    // the marker.
    let anchor = before
        .find(|e| !matches!(e.value().name(), "br" | "hr" | "table"))
        .filter(|e| e.value().name() == "a")
        .and_then(|e| e.value().attr("name"))
        .filter(|name| !name.starts_with("rfc."))
        .map_or_else(|| format!("rfc.section.{number}"), str::to_owned);
    Some(Numbered {
        number: number.to_owned(),
        title: title_after(el, number),
        anchor,
    })
}

/// A heading that carries its own `rfc.section.N` or `rfc.appendix.A` id.
/// The author's anchor is the id of a link inside it; a heading without
/// one keeps its `rfc.` id. Other ids (`rfc.references`, `rfc.authors`)
/// are unnumbered headings.
fn openid_id_heading(el: ElementRef, id: &str) -> Option<Numbered> {
    let number = id
        .strip_prefix("rfc.section.")
        .or_else(|| id.strip_prefix("rfc.appendix."))?;
    if !is_section_number(number) {
        return None;
    }
    let anchor = el
        .child_elements()
        .filter_map(|c| c.value().id())
        .find(|a| !a.starts_with("rfc."))
        .unwrap_or(id);
    Some(Numbered {
        number: number.to_owned(),
        title: title_after(el, number),
        anchor: anchor.to_owned(),
    })
}

/// The section number in an RFC anchor: `4.3` in `section-4.3`, `A.1` in
/// `appendix-A.1`. `None` for anchors such as `section-abstract`.
fn section_number(anchor: &str) -> Option<&str> {
    let number = anchor
        .strip_prefix("section-")
        .or_else(|| anchor.strip_prefix("appendix-"))?;
    is_section_number(number).then_some(number)
}

/// `4`, `4.3.1`, `A` or `A.1`: digits, or one capital letter, then
/// dot-separated digits.
fn is_section_number(number: &str) -> bool {
    let mut parts = number.split('.');
    let first = parts.next().unwrap_or_default();
    let first_ok = (!first.is_empty() && first.bytes().all(|b| b.is_ascii_digit()))
        || (first.len() == 1 && first.bytes().all(|b| b.is_ascii_uppercase()));
    first_ok && parts.all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The heading's text after `Appendix`, the number and its dot.
fn title_after(el: ElementRef, number: &str) -> String {
    let text = collapse(&el.text().collect::<String>());
    let rest = text.strip_prefix("Appendix ").unwrap_or(&text);
    match rest.strip_prefix(number) {
        Some(rest) => rest.trim_start_matches('.').trim().to_owned(),
        None => text,
    }
}

/// `text` with each run of whitespace, no-break spaces included, as one
/// space, and none at either end.
fn collapse(text: &str) -> String {
    text.split(|c: char| c.is_whitespace())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Drops the page footers an older RFC writes outside a `grey` span, as
/// rfc-editor.org does on the last page: an unindented line ending in
/// `[Page 76]`. A blank line left after another blank line goes too, and
/// each heading moves to its line's new index.
fn drop_page_footers(lines: Vec<String>, headings: &mut [Heading]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::with_capacity(lines.len());
    let mut new_index = Vec::with_capacity(lines.len());
    for line in lines {
        new_index.push(kept.len());
        let blank_after_blank = line.is_empty() && kept.last().is_none_or(String::is_empty);
        if !is_page_footer(&line) && !blank_after_blank {
            kept.push(line);
        }
    }
    for heading in headings {
        heading.line = new_index.get(heading.line).copied().unwrap_or(kept.len());
    }
    kept
}

/// `Hardt   Standards Track   [Page 76]`: unindented, ending in a page
/// number in brackets.
fn is_page_footer(line: &str) -> bool {
    let unindented = line.starts_with(|c: char| !c.is_whitespace());
    let page = line
        .rsplit_once("[Page ")
        .and_then(|(_, rest)| rest.strip_suffix(']'));
    unindented && page.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Adds an older RFC's unnumbered headings, such as "Author's Address",
/// after its first section heading; each ends the section before it.
///
/// The page doesn't mark them, and some RFCs write body text and diagrams
/// in the first column too. So a heading is a line there that reads as a
/// title ([`is_title`]), stands alone between blank lines and has indented
/// text under it. A line that comes more than once is a running page header.
/// Any other line stays in the section it is in.
fn add_plain_headings(lines: &[String], headings: &mut Vec<Heading>) {
    let Some(first) = headings
        .iter()
        .find(|h| h.numbered.is_some())
        .map(|h| h.line)
    else {
        return;
    };
    let known: HashSet<usize> = headings.iter().map(|h| h.line).collect();
    let mut titles: Vec<usize> = Vec::new();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for (n, line) in lines.iter().enumerate().skip(first + 1) {
        if known.contains(&n) || !is_title(line) {
            continue;
        }
        *count.entry(line).or_default() += 1;
        // Two blank lines never follow each other.
        let alone = lines[n - 1].is_empty() && lines.get(n + 1).is_some_and(String::is_empty);
        let text_below = lines
            .get(n + 2)
            .is_some_and(|l| l.starts_with(char::is_whitespace));
        if alone && text_below {
            titles.push(n);
        }
    }
    titles.retain(|&n| count[lines[n].as_str()] == 1);
    headings.extend(titles.into_iter().map(|line| Heading {
        line,
        numbered: None,
    }));
    headings.sort_by_key(|h| h.line);
}

/// Whether an unindented line reads as a title: words and no other text,
/// each capitalised unless it is as short as "from", with no punctuation at
/// the end and no run of spaces except after a label, as in
/// `APPENDIX A:  Examples`. `where:`, a sentence, a table row and a line of
/// grammar don't.
fn is_title(line: &str) -> bool {
    let words_only = line
        .chars()
        .all(|c| c.is_alphabetic() || " '\u{2019}-:,/&()".contains(c));
    line.starts_with(char::is_uppercase)
        && line.ends_with(|c: char| c.is_alphabetic() || c == ')')
        && words_only
        && line
            .match_indices("  ")
            .all(|(at, _)| line[..at].trim_end().ends_with([':', '-']))
        && line
            .split(' ')
            .all(|word| !word.starts_with(char::is_lowercase) || word.chars().count() <= 4)
}

/// Builds the lines: collapses whitespace outside `<pre>`, keeps it inside,
/// and never writes two blank lines in a row.
#[derive(Default)]
struct Writer {
    lines: Vec<String>,
    line: String,
    /// A list item's `3. ` or `- `, written before the item's first text,
    /// so it stays on that text's line when a `<p>` inside the item starts
    /// a new paragraph.
    label: Option<String>,
    /// How many `<dd>`s of a spec page are open: each indents a line, up
    /// to [`MAX_DEFINITION_DEPTH`].
    definitions: usize,
    /// The line after the latest `<dt>` that wrote a term: where its
    /// definition starts.
    term_end: Option<usize>,
    /// Whether a `<dd>` opened right after its term and wrote nothing
    /// yet: no blank line goes between a term and its definition. A
    /// `<dd>` after an empty `<dt>` is a paragraph of its own.
    hanging: bool,
    /// How many cells of a spec page's table row have opened.
    cells: usize,
}

impl Writer {
    /// Text outside `<pre>`: each run of whitespace becomes one space, and
    /// a line never starts with one.
    fn text(&mut self, text: &str) {
        for c in text.chars() {
            if c.is_whitespace() {
                if !self.line.is_empty() && !self.line.ends_with(' ') {
                    self.line.push(' ');
                }
            } else {
                self.write_indent();
                self.write_label();
                self.line.push(c);
            }
        }
    }

    /// Starts an empty line at the indent. A definition has its first
    /// text now.
    fn write_indent(&mut self) {
        self.hanging = false;
        if self.line.is_empty() {
            let depth = self.definitions.min(MAX_DEFINITION_DEPTH);
            self.line
                .extend(std::iter::repeat_n(' ', depth * DEFINITION_INDENT));
        }
    }

    /// Ends a table cell that is not its row's last: ` | ` after text, and
    /// `| ` where the line has none, so an empty first cell leaves the row
    /// starting with `|` and an empty cell between two leaves `a |  | c`.
    fn cell_separator(&mut self) {
        self.write_indent();
        self.write_label();
        if self.line.trim().is_empty() {
            self.line.push_str("| ");
        } else {
            if !self.line.ends_with("| ") {
                self.line.truncate(self.line.trim_end().len());
            }
            self.line.push_str(" | ");
        }
    }

    fn write_label(&mut self) {
        if let Some(label) = self.label.take() {
            self.line.push_str(&label);
        }
    }

    /// Text inside `<pre>`, kept as written apart from no-break spaces.
    fn pre_text(&mut self, text: &str) {
        let mut segments = text.split('\n');
        if let Some(first) = segments.next() {
            self.push_str_pre(first);
        }
        for segment in segments {
            self.push_line();
            self.push_str_pre(segment);
        }
    }

    fn push_str_pre(&mut self, segment: &str) {
        if !segment.trim().is_empty() {
            self.write_indent();
            self.write_label();
        }
        self.line
            .extend(segment.chars().map(|c| if c == '\u{a0}' { ' ' } else { c }));
    }

    /// `<br>`: a new line, which inside `<pre>` may be blank.
    fn break_line(&mut self, pre_depth: &usize) {
        if *pre_depth > 0 {
            self.push_line();
        } else {
            self.end_line();
        }
    }

    /// Ends the current line, if it has any text.
    fn end_line(&mut self) {
        if !self.line.trim().is_empty() {
            self.push_line();
        } else {
            self.line.clear();
        }
    }

    /// Ends the current line and leaves a blank line after it.
    fn end_paragraph(&mut self) {
        self.end_line();
        self.push_line();
    }

    /// The index of the line the next text lands on.
    fn next_line(&self) -> usize {
        self.lines.len()
    }

    /// Writes the current line, trimmed at the end. A blank line is
    /// dropped at the start and after another blank line.
    fn push_line(&mut self) {
        let line = std::mem::take(&mut self.line);
        let line = line.trim_end();
        if line.is_empty() && (self.hanging || self.lines.last().is_none_or(String::is_empty)) {
            return;
        }
        self.lines.push(line.to_owned());
    }

    fn finish(mut self) -> Vec<String> {
        self.end_line();
        self.lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_numbers() {
        for good in ["1", "4.3", "3.1.3.7", "12", "A", "A.1", "B.10"] {
            assert!(is_section_number(good), "{good}");
        }
        for bad in [
            "",
            "abstract",
            "boilerplate.1",
            "toc.1",
            "4.",
            ".4",
            "4..3",
            "AB",
            "a",
            "4.a",
        ] {
            assert!(!is_section_number(bad), "{bad}");
        }
        assert_eq!(section_number("section-4.3"), Some("4.3"));
        assert_eq!(section_number("appendix-A.1"), Some("A.1"));
        assert_eq!(section_number("section-abstract"), None);
        assert_eq!(section_number("name-introduction"), None);
        assert_eq!(section_number("section-a.1"), None);
    }

    #[test]
    fn rfc_v3_numbers() {
        let number = |anchor| rfc_v3_number(anchor);
        assert_eq!(number("section-4.3").as_deref(), Some("4.3"));
        assert_eq!(number("appendix-A.1").as_deref(), Some("A.1"));
        assert_eq!(number("section-appendix.a").as_deref(), Some("A"));
        assert_eq!(number("section-a.1").as_deref(), Some("A.1"));
        assert_eq!(number("section-b.10.2").as_deref(), Some("B.10.2"));
        for bad in [
            "section-abstract",
            "section-toc.1",
            "section-appendix.",
            "section-appendix.ab",
            "section-appendix.a.",
            "section-a.x",
            "section-",
            "name-a.1",
        ] {
            assert_eq!(number(bad), None, "{bad}");
        }
    }

    #[test]
    fn page_footers_outside_grey_spans_are_dropped() {
        let html = Html::parse_document(
            "<pre><span class=\"h2\"><a class=\"selflink\" id=\"section-1\">1</a>.  Intro</span>\n\
             \n   Text.\n\nHardt     Standards Track     [Page 76]\n\n   See [Page 2].\n</pre>",
        );
        let rendered = render(&html, Layout::Spec(SpecFormat::RfcText));
        assert_eq!(
            rendered.lines,
            ["1.  Intro", "", "   Text.", "", "   See [Page 2]."]
        );
        assert_eq!(rendered.headings[0].line, 0);
        assert!(is_page_footer(
            "Hardt (editor)    Standards Track    [Page 3]"
        ));
        assert!(!is_page_footer("   indented text [Page 3]"));
        assert!(!is_page_footer("Hardt [Page ]"));
        assert!(!is_page_footer("Hardt [Page 3] and more"));
    }

    /// An OpenID page's definition list, a table and both kinds of
    /// tooltip link: to a bibliography entry and to a section.
    const DEFINITIONS: &str = "<h3>2. ID Token</h3>\
        <p>Per <a class='info' href='#JWS'>JWS<span> (</span><span class='info'>Jones, M., \
        &ldquo;JSON Web Signature (JWS),&rdquo; May 2015.</span><span>)</span></a> [JWS] and \
        <a class='info' href='#Validation'>Section 3<span> (</span><span class='info'>Validation\
        </span><span>)</span></a>, octets of UTF-8 <a class='info' href='#RFC3629'>[RFC3629]\
        <span> (</span><span class='info'>Yergeau, F., &ldquo;UTF-8,&rdquo; 2003.</span>\
        <span>)</span></a> text.</p>\
        <p>See <a class='info' href='#JWS'><span>the JWS</span> spec<span> (</span>\
        <span class='info'>Jones, M.</span><span>)</span></a>.</p>\
        <dl><dt>auth_time</dt><dd>Time of authentication. This Claim is REQUIRED.\
        <dl><dt>inner</dt><dd>Nested.<pre>  {\n  }</pre></dd></dl></dd>\
        <dt>nonce</dt><dd>String value.</dd></dl>\
        <table><tr><th>Member</th><th>Type</th><th>Description</th></tr>\
        <tr><td>profile</td><td>string</td><td>URL of the page.</td></tr>\
        <tr><td></td><td>second</td></tr></table>\
        <table><tr><td class=\"author-text\"><a name=\"JWS\">[JWS]</a></td>\
        <td class=\"author-text\">Jones, M.</td></tr>\
        </table>";

    #[test]
    fn a_spec_pages_definition_hangs_under_its_term_and_its_cells_stay_apart() {
        let html = Html::parse_document(DEFINITIONS);
        let rendered = render(&html, Layout::Spec(SpecFormat::OpenId));
        assert_eq!(
            rendered.lines,
            [
                "2. ID Token",
                "",
                "Per JWS [JWS] and Section 3 (Validation), octets of UTF-8 [RFC3629] text.",
                "",
                "See the JWS spec.",
                "",
                "auth_time",
                "    Time of authentication. This Claim is REQUIRED.",
                "",
                "    inner",
                "        Nested.",
                "",
                "          {",
                "          }",
                "",
                "nonce",
                "    String value.",
                "",
                "Member | Type | Description",
                "profile | string | URL of the page.",
                "| second",
                "",
                "[JWS] | Jones, M.",
            ]
        );
    }

    /// An xml2rfc v3 page often puts a definition's text in `<p>`s: the
    /// first still hangs on the line after its term.
    #[test]
    fn a_definition_that_starts_with_a_paragraph_hangs_under_its_term() {
        let html = Html::parse_document(
            "<dl><dt>alg:</dt><dd><p>An identifier.</p><p>It MUST NOT be none.</p></dd>\
             <dt>empty:</dt><dd></dd>\
             <dt></dt><dd><ul><li>An item.</li></ul></dd>\
             <dt>jwk:</dt><dd><pre>{\n}</pre><p>The key.</p></dd></dl><p>After.</p>",
        );
        let rendered = render(&html, Layout::Spec(SpecFormat::RfcV3));
        assert_eq!(
            rendered.lines,
            [
                "alg:",
                "    An identifier.",
                "",
                "    It MUST NOT be none.",
                "",
                "empty:",
                "",
                "    - An item.",
                "",
                "jwk:",
                "    {",
                "    }",
                "",
                "    The key.",
                "",
                "After.",
            ]
        );
    }

    /// Cells keep their place in a row: an empty one leaves its
    /// separators, and a row whose first cell is empty starts with `|`.
    #[test]
    fn an_empty_cell_keeps_its_place_in_the_row() {
        let html = Html::parse_document(
            "<table><tr><td>a</td><td></td><td>c</td></tr>\
             <tr><td></td><td>second</td><td>third</td></tr>\
             <tr><td>x </td><td> y</td><td></td></tr></table>",
        );
        let rendered = render(&html, Layout::Spec(SpecFormat::OpenId));
        assert_eq!(rendered.lines, ["a |  | c", "| second | third", "x | y |"]);
    }

    /// Each open `<dd>` indents a line only up to a depth, so nesting
    /// can't square the size of the text.
    #[test]
    fn deeply_nested_definitions_render_to_text_of_linear_size() {
        let depth = 3000;
        let page = format!(
            "{}{}",
            "<dl><dd>x".repeat(depth),
            "</dd></dl>".repeat(depth)
        );
        let html = Html::parse_document(&page);
        let rendered = render(&html, Layout::Spec(SpecFormat::OpenId));
        let widest = rendered.lines.iter().map(String::len).max().unwrap();
        assert_eq!(widest, MAX_DEFINITION_DEPTH * DEFINITION_INDENT + 1);
        let bytes: usize = rendered.lines.iter().map(|l| l.len() + 1).sum();
        assert!(bytes < page.len() * 4, "{bytes} for {}", page.len());
        // Text after the definitions is back at the margin.
        let html = Html::parse_document("<dl><dd>a<dl><dd>b</dd></dl></dd></dl><p>c</p>");
        let rendered = render(&html, Layout::Spec(SpecFormat::OpenId));
        assert_eq!(rendered.lines.last().map(String::as_str), Some("c"));
    }

    /// One link with very many spans is read once, not once per span.
    #[test]
    fn a_link_with_many_spans_renders_in_linear_time() {
        let spans = 60_000;
        let page = format!(
            "<h3>1. T</h3><p><a class='info' href='#R'>{}[R]</a></p>\
             <table><tr><td class=\"author-text\"><a name=\"R\">[R]</a></td></tr></table>",
            "<span>x</span>".repeat(spans)
        );
        let html = Html::parse_document(&page);
        let started = std::time::Instant::now();
        let rendered = render(&html, Layout::Spec(SpecFormat::OpenId));
        let took = started.elapsed();
        assert_eq!(rendered.lines[2].len(), spans + "[R]".len());
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");

        // Spans that could each be an entry, in a link with no text and
        // no entry in the bibliography: its verdict is still read once.
        let page = format!(
            "<h3>1. T</h3><p><a class='info' href='#none'>{}</a> end</p>",
            "<span class='info'>x</span>".repeat(spans)
        );
        let html = Html::parse_document(&page);
        let started = std::time::Instant::now();
        let rendered = render(&html, Layout::Spec(SpecFormat::OpenId));
        let took = started.elapsed();
        assert_eq!(rendered.lines[2].len(), spans + " end".len());
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
    }

    /// A page that is no spec keeps its text as it was: nothing indented,
    /// cells a space apart and every span's text.
    #[test]
    fn a_generic_pages_definitions_and_cells_are_as_they_were() {
        let html = Html::parse_document(DEFINITIONS);
        let rendered = render(&html, Layout::Generic);
        let lines = rendered.lines;
        assert!(lines.contains(&"auth_time".to_owned()), "{lines:?}");
        assert!(
            lines.contains(&"Time of authentication. This Claim is REQUIRED.".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"profile string URL of the page.".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines.iter().any(|l| l.contains("(Yergeau, F.")),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .all(|l| !l.starts_with(' ') || l.contains('{') || l.contains('}'))
        );
    }

    #[test]
    fn collapse_handles_no_break_spaces() {
        assert_eq!(
            collapse("3.1.3.7.\u{a0}\n  ID Token\tValidation "),
            "3.1.3.7. ID Token Validation"
        );
    }

    #[test]
    fn lists_are_numbered_from_their_start() {
        let html = Html::parse_document(
            "<section id=\"section-1\"><h2><a class=\"section-number\">1. </a>Lists</h2>\
             <ol start=\"3\"><li>three</li><li>four</li></ol>\
             <ol type=\"a\"><li>first</li><li>second</li></ol>\
             <ul><li>dot</li></ul></section>",
        );
        let lines = render(&html, Layout::Spec(SpecFormat::RfcV3)).lines;
        assert_eq!(
            lines,
            [
                "1. Lists",
                "",
                "3. three",
                "4. four",
                "",
                "a. first",
                "b. second",
                "",
                "- dot"
            ]
        );
    }

    #[test]
    fn list_numbers_past_u32_max_keep_counting() {
        let html = Html::parse_document(
            "<section id=\"section-1\"><h2><a class=\"section-number\">1. </a>Big</h2>\
             <ol start=\"4294967295\"><li>max</li><li>past</li></ol></section>",
        );
        let lines = render(&html, Layout::Spec(SpecFormat::RfcV3)).lines;
        assert_eq!(lines, ["1. Big", "", "4294967295. max", "4294967296. past"]);
    }

    #[test]
    fn an_empty_item_label_does_not_leak_out_of_its_list() {
        let html = Html::parse_document(
            "<section id=\"section-1\"><h2><a class=\"section-number\">1. </a>Empty</h2>\
             <ol><li></li></ol><p>MUST validate.</p></section>",
        );
        let lines = render(&html, Layout::Spec(SpecFormat::RfcV3)).lines;
        assert_eq!(lines, ["1. Empty", "", "MUST validate."]);
    }
}

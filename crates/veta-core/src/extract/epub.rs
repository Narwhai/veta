//! A book's package metadata: the Dublin Core fields, EPUB 3's refinements of them, and the
//! series Calibre adds.

use std::path::Path;

use rbook::Epub;
use rbook::epub::metadata::EpubMetadata;

use super::{Failure, language, push};
use crate::item::Metadata;
use crate::property::id;
use crate::value::PartialDate;

pub fn read(path: &Path) -> Result<Metadata, Failure> {
    let epub = Epub::options()
        .skip_manifest(true)
        .skip_spine(true)
        .skip_toc(true)
        .open(path)
        .map_err(|e| Failure::File(format!("Not a readable EPUB: {e}")))?;
    Ok(metadata(&epub.metadata()))
}

fn metadata(book: &EpubMetadata<'_>) -> Metadata {
    let mut out = Metadata::new();
    if let Some(title) = book.title() {
        push(&mut out, id::TITLE, title.value());
    }
    for person in book.creators().chain(book.contributors()) {
        let role = person.main_role().map(|r| r.code().to_lowercase());
        let is_creator = person.property().as_str() == "dc:creator";
        let name = person.value().trim();
        match role.as_deref() {
            _ if name.eq_ignore_ascii_case("unknown") => {}
            Some("trl") => push(&mut out, id::TRANSLATOR, name),
            None | Some("aut") if is_creator => push(&mut out, id::AUTHOR, name),
            _ => {}
        }
    }
    for publisher in book.publishers().take(1) {
        push(&mut out, id::PUBLISHER, publisher.value());
    }
    // Calibre writes the year 101 for a date it doesn't know, which isn't read as one.
    if let Some(date) = book.published_entry().and_then(|e| PartialDate::parse(e.value())) {
        push(&mut out, id::PUBLISHED, date.to_string());
    }
    if let Some(description) = book.description() {
        push(&mut out, id::DESCRIPTION, plain_text(description.value()));
    }
    for name in book.languages().filter_map(|l| language::name(l.value())) {
        push(&mut out, id::LANGUAGE, name);
    }
    for tag in book.tags() {
        push(&mut out, id::GENRE, tag.value());
    }
    for isbn in book.identifiers().filter_map(|i| isbn(i.value())) {
        push(&mut out, id::ISBN, isbn);
    }
    if let Some((name, number)) = series(book) {
        push(&mut out, id::SERIES, name);
        push(&mut out, id::SERIES_NUMBER, number.unwrap_or_default());
    }
    out
}

fn series(book: &EpubMetadata<'_>) -> Option<(String, Option<String>)> {
    let number = |s: &str| s.trim().parse::<f64>().ok().map(|n| n.to_string());
    if let Some(name) = book.by_property("calibre:series").next() {
        let index = book.by_property("calibre:series_index").next();
        return Some((name.value().to_owned(), index.and_then(|i| number(i.value()))));
    }
    let collection = book.by_property("belongs-to-collection").find(|c| {
        // A "set" is a boxed set or an anthology, not a series.
        c.refinements().by_property("collection-type").next().is_none_or(|t| t.value() == "series")
    })?;
    let position = collection.refinements().by_property("group-position").next().and_then(|p| number(p.value()));
    Some((collection.value().to_owned(), position))
}

/// The ISBN-13 in an identifier ("urn:isbn:…", "978-…", Verso's "a978…"), checked by its last digit. An ISBN-10 is
/// turned into the ISBN-13 for the same book.
fn isbn(identifier: &str) -> Option<String> {
    let lower = identifier.to_lowercase();
    let value =
        lower.rsplit(':').next()?.trim_start_matches(|c: char| c.is_alphabetic() || c.is_whitespace()).trim_end();
    if value.chars().any(|c| !(c.is_ascii_digit() || matches!(c, '-' | ' ' | 'x'))) {
        return None;
    }
    let digits: Vec<u32> = value.chars().filter_map(|c| if c == 'x' { Some(10) } else { c.to_digit(10) }).collect();
    let check = |twelve: &[u32]| {
        (10 - twelve.iter().enumerate().map(|(i, d)| if i % 2 == 0 { *d } else { d * 3 }).sum::<u32>() % 10) % 10
    };
    let thirteen = match digits.len() {
        13 if digits[..2] == [9, 7] && digits[12] == check(&digits[..12]) => digits,
        10 if digits.iter().enumerate().map(|(i, d)| d * (10 - i as u32)).sum::<u32>() % 11 == 0 => {
            let mut twelve = vec![9, 7, 8];
            twelve.extend(&digits[..9]);
            twelve.push(check(&twelve));
            twelve
        }
        _ => return None,
    };
    // An x is only a check digit in an ISBN-10, which the sums above don't all rule out.
    thirteen.iter().map(|&d| char::from_digit(d, 10)).collect()
}

/// A description's text without its HTML. Blocks end their line.
fn plain_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            rest = &rest[open..];
            break;
        };
        let tag = rest[open + 1..open + close].trim_start_matches('/').to_lowercase();
        let name: String = tag.chars().take_while(char::is_ascii_alphanumeric).collect();
        if matches!(name.as_str(), "p" | "br" | "div" | "li" | "h1" | "h2" | "h3" | "h4" | "blockquote" | "tr") {
            out.push('\n');
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    for (entity, text) in [
        ("&nbsp;", " "),
        ("&#160;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ] {
        out = out.replace(entity, text);
    }
    let lines = out.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty());
    lines.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isbns_are_checked_and_written_one_way() {
        let want = Some("9780385533225".to_owned());
        for given in [
            "9780385533225",
            "urn:isbn:9780385533225",
            "978-0-385-53322-5",
            "ISBN 978 0385533225",
            "a9780385533225",
            "0385533225",
        ] {
            assert_eq!(isbn(given), want, "{given}");
        }
        assert_eq!(isbn("080442957X").as_deref(), Some("9780804429573"));
        for bad in ["9780385533226", "urn:uuid:12345678-1234-1234-1234-123456789012", "", "1234567890123", "B00ABCDEFG"]
        {
            assert_eq!(isbn(bad), None, "{bad}");
        }
    }

    #[test]
    fn descriptions_lose_their_markup() {
        assert_eq!(
            plain_text("<p>One &amp; <i>two</i></p>\n<p class=\"x\">Three<br/>four</p>"),
            "One & two\nThree\nfour"
        );
        assert_eq!(plain_text("a < b"), "a < b");
    }
}

//! A book's package metadata: the Dublin Core fields, EPUB 3's refinements of them, and the
//! series Calibre adds.

use std::path::Path;

use rbook::Epub;
use rbook::epub::metadata::EpubMetadata;

use super::{Failure, isbn, language, names, plain_text, push};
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
        // "Elder Race (9781250768711)".
        let title = title.value().trim();
        let numbered = title.strip_suffix(')').and_then(|t| t.rsplit_once(" (")).filter(|(_, n)| isbn(n).is_some());
        push(&mut out, id::TITLE, numbered.map_or(title, |(title, _)| title));
    }
    for person in book.creators().chain(book.contributors()) {
        let role = person.main_role().map(|r| r.code().to_lowercase());
        let is_creator = person.property().as_str() == "dc:creator";
        let name = person.value().trim();
        match role.as_deref() {
            _ if name.eq_ignore_ascii_case("unknown") => {}
            Some("trl") => names(name).into_iter().for_each(|n| push(&mut out, id::TRANSLATOR, n)),
            None | Some("aut") if is_creator => names(name).into_iter().for_each(|n| push(&mut out, id::AUTHOR, n)),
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
        // "FIC000000 Fiction / General": the trade's own code comes first.
        let tag = tag.value().trim();
        let is_code = |c: &str| c.len() == 9 && c.is_ascii() && c[3..].chars().all(|c| c.is_ascii_digit());
        push(&mut out, id::GENRE, tag.split_once(' ').filter(|(c, _)| is_code(c)).map_or(tag, |(_, rest)| rest));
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

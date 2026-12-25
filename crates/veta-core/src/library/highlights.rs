//! Highlights: stretches of a book someone marked, with what they noted. Each is an item too, after
//! the things and the people, so views list them and they have properties. Their color and note are
//! two of those. Like places they're kept by file, and go along when that goes to another item.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, params};

use super::change::Before;
use super::{Library, Result, unix_now};
use crate::item::{FileId, Highlight, Item, ItemId, Metadata, Parts, Source};
use crate::property::{ItemType, PropertyId, id};
use crate::value::text_key;

/// The colors there are, by name. The first is what one has that nobody chose for.
pub const COLORS: [&str; 5] = ["Yellow", "Green", "Blue", "Pink", "Purple"];

/// What's marked.
#[derive(Clone, Debug, Default)]
pub struct Marked {
    /// The words, with a blank line between paragraphs.
    pub text: String,
    /// The heading it's under.
    pub chapter: Option<String>,
    /// How far through the book it starts, from 0 to 1.
    pub at: f64,
    /// What the reader finds it by. Nothing else looks into it.
    pub place: String,
    pub color: String,
}

/// A highlight as it's stored.
#[derive(Clone, Debug)]
pub(super) struct Row {
    file: FileId,
    marked: Marked,
    added: i64,
}

/// What's typed on items of one type.
type Edits = HashMap<ItemId, Vec<(PropertyId, Vec<String>)>>;

impl Library {
    /// Every highlight in a book that's here, by book and in its order.
    pub fn highlights(&self) -> &[Item] {
        &self.items[self.everyone..]
    }

    /// The highlights in one book, in its order.
    pub fn highlights_in(&self, book: ItemId) -> impl Iterator<Item = &Item> {
        self.highlights().iter().filter(move |h| h.highlight.as_ref().is_some_and(|h| h.book == book))
    }

    /// Marks a stretch of a book.
    pub fn highlight(&mut self, file: FileId, marked: Marked) -> Result<(ItemId, Before)> {
        if self.file(file).is_none() {
            return Err("Unknown file".into());
        }
        if marked.text.trim().is_empty() {
            return Err("There's nothing to highlight.".into());
        }
        let id = ItemId::new();
        let row = Row { file, added: unix_now(), marked };
        let tx = self.begin()?;
        insert(&tx, id, &row)?;
        tx.commit()?;
        self.show_highlights()?;
        let mut before = Before::default();
        before.items = 1;
        before.highlights.push((id, None));
        Ok((id, before))
    }

    /// Takes highlights away, with their notes and all else that's typed on them.
    pub fn remove_highlights(&mut self, items: &[ItemId]) -> Result<Before> {
        let mut before = Before::default();
        let tx = self.db.transaction()?;
        for item in items {
            let Some(row) = read(&tx, *item)? else { continue };
            let mut stmt = tx.prepare_cached("SELECT property FROM edits WHERE item = ? ORDER BY id")?;
            let typed = stmt.query_map([item.to_string()], |r| r.get::<_, String>(0))?;
            for property in typed.collect::<rusqlite::Result<Vec<_>>>()? {
                before.note(&tx, *item, &PropertyId::new(property))?;
            }
            tx.execute("DELETE FROM items WHERE id = ?", [item.to_string()])?;
            before.highlights.push((*item, Some(row)));
            before.items += 1;
        }
        tx.commit()?;
        self.show_highlights()?;
        Ok(before)
    }

    /// What's typed on items of a type.
    pub(super) fn edits_on(&self, item_type: ItemType) -> Result<Edits> {
        let mut edits = Edits::new();
        let sql = "SELECT e.item, e.property, e.stored FROM edits e JOIN items i ON i.id = e.item WHERE i.type = ? ORDER BY e.id";
        let mut stmt = self.db.prepare(sql)?;
        let mut rows = stmt.query([item_type.code()])?;
        while let Some(row) = rows.next()? {
            let id = ItemId::parse(&row.get::<_, String>(0)?).ok_or("Unreadable item id")?;
            let stored = serde_json::from_str(&row.get::<_, String>(2)?)?;
            edits.entry(id).or_default().push((PropertyId::new(row.get::<_, String>(1)?), stored));
        }
        Ok(edits)
    }

    /// Reads the highlights again, which go by the books as they are now.
    pub(super) fn show_highlights(&mut self) -> Result<()> {
        self.items.truncate(self.everyone);
        let mut edits = self.edits_on(ItemType::Highlight)?;
        let books: HashMap<FileId, usize> =
            self.items().iter().enumerate().flat_map(|(at, i)| i.files.iter().map(move |f| (f.id, at))).collect();
        let mut found: Vec<(usize, f64, Item)> = Vec::new();
        let mut stmt = self.db.prepare(SELECT)?;
        let mut rows = stmt.query([None::<String>])?;
        while let Some(row) = rows.next()? {
            let id = ItemId::parse(&row.get::<_, String>(0)?).ok_or("Unreadable item id")?;
            let row = Row::read(row)?;
            // One in a folder that was removed comes back with it.
            let Some(&at) = books.get(&row.file) else { continue };
            let place = row.marked.at;
            found.push((at, place, self.describe(id, row, &self.items[at], edits.remove(&id).unwrap_or_default())));
        }
        drop(rows);
        drop(stmt);
        let mut counts = vec![0; self.things];
        found.iter().for_each(|(at, _, _)| counts[*at] += 1);
        self.items.iter_mut().zip(counts).for_each(|(item, count)| item.count_highlights(count));
        found.sort_by(|(a, from, i), (b, to, j)| a.cmp(b).then(from.total_cmp(to)).then(i.id.cmp(&j.id)));
        self.items.extend(found.into_iter().map(|(_, _, item)| item));
        self.place();
        Ok(())
    }

    fn describe(&self, id: ItemId, row: Row, book: &Item, edits: Vec<(PropertyId, Vec<String>)>) -> Item {
        let Marked { text, chapter, at, place, color } = row.marked;
        let said = Metadata::from([
            (id::TITLE.into(), vec![text.clone()]),
            (id::AUTHOR.into(), book.value(id::AUTHOR).texts().to_vec()),
            (id::COLOR.into(), vec![color]),
        ]);
        let counted: Metadata = BTreeMap::from([
            (id::BOOK.into(), vec![book.title().to_owned()]),
            (id::CHAPTER_TITLE.into(), chapter.into_iter().collect()),
        ]);
        let parts = Parts { said, counted, edits, ..Parts::new(id, ItemType::Highlight, row.added) };
        let mut item = Item::resolve(&self.catalog, parts);
        item.highlight = Some(Arc::new(Highlight { book: book.id, file: row.file, at, place, text }));
        item
    }

    /// Highlights as Markdown: a quote each, under its chapter, with the note after it.
    pub fn highlights_as_markdown(&self, book: ItemId) -> String {
        let Some(found) = self.item(book) else { return String::new() };
        let mut out = format!("# {}\n", found.title());
        let authors = found.value(id::AUTHOR).texts().join(", ");
        if !authors.is_empty() {
            out += &format!("\n{authors}\n");
        }
        let mut under = None;
        for item in self.highlights_in(book) {
            let chapter = item.value(id::CHAPTER_TITLE).texts().first();
            if chapter != under
                && let Some(chapter) = chapter
            {
                out += &format!("\n## {chapter}\n");
            }
            under = chapter;
            let quote: Vec<String> = item.title().lines().map(|l| format!("> {l}").trim_end().to_owned()).collect();
            out += &format!("\n{}\n", quote.join("\n"));
            if let Some(note) = item.value(id::NOTE).texts().first() {
                out += &format!("\n{note}\n");
            }
        }
        out
    }
}

/// One of the colors, however it's typed.
pub(super) fn color(name: &str) -> Result<String> {
    let found = COLORS.iter().find(|c| text_key(c) == text_key(name));
    found.map(|c| (*c).to_owned()).ok_or_else(|| format!("The colors are {}.", COLORS.join(", ")).into())
}

const SELECT: &str = "SELECT h.item, h.file, h.at, h.text, h.chapter, h.color, h.place, i.added
    FROM highlights h JOIN items i ON i.id = h.item WHERE ?1 IS NULL OR h.item = ?1";

impl Row {
    fn read(row: &rusqlite::Row) -> rusqlite::Result<Row> {
        Ok(Row {
            file: FileId(row.get(1)?),
            marked: Marked {
                at: row.get(2)?,
                text: row.get(3)?,
                chapter: row.get(4)?,
                color: row.get(5)?,
                place: row.get(6)?,
            },
            added: row.get(7)?,
        })
    }
}

fn read(db: &Connection, item: ItemId) -> Result<Option<Row>> {
    Ok(db.query_row(SELECT, [Some(item.to_string())], Row::read).optional()?)
}

fn insert(db: &Connection, item: ItemId, row: &Row) -> Result<()> {
    let Row { file, marked, added } = row;
    let id = item.to_string();
    db.execute("INSERT INTO items(id, type, added) VALUES (?,?,?)", params![id, ItemType::Highlight.code(), added])?;
    db.execute(
        "INSERT INTO highlights(item, file, at, text, chapter, color, place) VALUES (?,?,?,?,?,?,?)",
        params![id, file.0, marked.at, marked.text, marked.chapter, marked.color, marked.place],
    )?;
    Ok(())
}

/// Puts a highlight back as it was, or takes it away if it wasn't there.
pub(super) fn put_back(db: &Connection, item: ItemId, row: Option<&Row>) -> Result<()> {
    db.execute("DELETE FROM items WHERE id = ?", [item.to_string()])?;
    row.map_or(Ok(()), |row| insert(db, item, row))
}

/// Whether an item only has a property from the book it's in, where it's changed instead.
pub(super) fn is_the_books(item: &Item, property: &PropertyId) -> bool {
    item.highlight.is_some() && item.source(property.as_str()) == Some(Source::Parts) && property.as_str() == id::AUTHOR
}

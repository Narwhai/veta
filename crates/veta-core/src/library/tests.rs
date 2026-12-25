//! The library against real folders and files in a temporary place.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::*;
use crate::item::Source;
use crate::online::{Aired, Answer, Credit, Film, Lookup, Match, PersonDetails, Role, Season, Service, Titles, Work};
use crate::property::id;
use crate::query::{Condition, Node, Operator, evaluate};
use crate::value::Value;

/// A folder that's deleted with the test, and a library kept in it.
struct Place {
    dir: PathBuf,
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Place {
    fn new() -> Place {
        let dir = std::env::temp_dir().join(format!("veta-test-{}", Uuid::now_v7()));
        fs::create_dir_all(&dir).unwrap();
        Place { dir: dir.canonicalize().unwrap() }
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.join(path)
    }

    /// Writes a small EPUB. `extra` goes in its metadata.
    fn book(&self, path: &str, title: &str, author: &str, extra: &str) -> PathBuf {
        self.package(path, title, author, extra, "", &[])
    }

    /// Writes an EPUB with more in its manifest, and the files that names.
    fn package(
        &self,
        path: &str,
        title: &str,
        author: &str,
        extra: &str,
        manifest: &str,
        files: &[(&str, &[u8])],
    ) -> PathBuf {
        let full = self.path(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(fs::File::create(&full).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, text) in [
            ("mimetype", "application/epub+zip".to_owned()),
            (
                "META-INF/container.xml",
                r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>
                <rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#
                    .to_owned(),
            ),
            (
                "book.opf",
                format!(
                    r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
                    <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="uid">x</dc:identifier>
                    <dc:title>{title}</dc:title><dc:creator>{author}</dc:creator><dc:language>en-GB</dc:language>{extra}
                    </metadata><manifest><item id="a" href="a.xhtml" media-type="application/xhtml+xml"/>{manifest}</manifest>
                    <spine><itemref idref="a"/></spine></package>"#
                ),
            ),
            ("a.xhtml", "<html/>".to_owned()),
        ] {
            zip.start_file(name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        for (name, bytes) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        full
    }

    fn open(&self) -> Library {
        let (library, warnings) = Library::open(&self.path("data")).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        library
    }

    /// A library of the `books` folder, scanned.
    fn library(&self) -> Library {
        fs::create_dir_all(self.path("books")).unwrap();
        let mut library = self.open();
        library.add_root(&self.path("books")).unwrap();
        scan(&mut library);
        library
    }
}

fn scan(library: &mut Library) -> Report {
    let found = crate::scan::scan(&library.known().unwrap(), |_, _, _| true).unwrap();
    library.apply(found).unwrap()
}

fn titles(library: &Library) -> Vec<&str> {
    library.items().iter().map(Item::title).collect()
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

fn rename(from: &Path, to: &Path) {
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::rename(from, to).unwrap();
}

#[test]
fn a_scan_reads_books_once() {
    let place = Place::new();
    place.book(
        "books/b.epub",
        "The Left Hand of Darkness",
        "Ursula K. Le Guin",
        r##"<dc:date>1969-03</dc:date><dc:publisher>Ace</dc:publisher><dc:subject>SF</dc:subject>
        <dc:identifier>urn:isbn:9780441478125</dc:identifier><dc:contributor id="t">Someone</dc:contributor>
        <meta refines="#t" property="role">trl</meta><dc:description>&lt;p&gt;Winter.&lt;/p&gt;</dc:description>
        <meta property="belongs-to-collection" id="c">Hainish Cycle</meta>
        <meta refines="#c" property="collection-type">series</meta><meta refines="#c" property="group-position">4</meta>"##,
    );
    fs::write(place.path("books/notes.txt"), "not kept").unwrap();
    let library = place.library();
    let [book] = library.items() else { panic!("one item") };
    for (id, value) in [
        (id::TITLE, text("The Left Hand of Darkness")),
        (id::AUTHOR, Value::List(vec!["Ursula K. Le Guin".into()])),
        (id::TRANSLATOR, Value::List(vec!["Someone".into()])),
        (id::PUBLISHER, text("Ace")),
        (id::YEAR, Value::Number(1969.0)),
        (id::LANGUAGE, Value::List(vec!["English".into()])),
        (id::ISBN, Value::List(vec!["9780441478125".into()])),
        (id::DESCRIPTION, text("Winter.")),
        (id::SERIES, text("Hainish Cycle")),
        (id::SERIES_NUMBER, Value::Number(4.0)),
        (id::FORMAT, Value::List(vec!["EPUB".into()])),
    ] {
        assert_eq!(book.value(id), &value, "{id}");
    }
    assert_eq!(book.value(id::ADDED), &Value::Date(crate::value::PartialDate::local(unix_now())));
    let known = library.known().unwrap();
    let mut stages = Vec::new();
    let found = crate::scan::scan(&known, |stage, _, total| {
        stages.push((stage, total));
        true
    });
    assert!(found.unwrap().readings.is_empty());
    assert_eq!(stages.last(), Some(&(crate::scan::Stage::Reading, 0)), "nothing is read again");
    assert!(crate::scan::scan(&known, |_, _, _| false).is_none(), "a scan can be stopped");
}

#[test]
fn edits_survive_moves_renames_changes_and_restarts() {
    let place = Place::new();
    let first = place.book("books/a.epub", "Dune", "Frank Herbert", "");
    let mut library = place.library();
    let item = library.items()[0].id;
    library.set(item, &id::RATING.into(), &["9.50".into()]).unwrap();
    library.set(item, &id::TITLE.into(), &["Dune (my copy)".into()]).unwrap();

    rename(&first, &place.path("books/sf/dune.epub"));
    let report = scan(&mut library);
    assert_eq!((report.moved, report.added, report.missing), (1, 0, 0));

    // Changed where it is: other tools rewrite a book's metadata.
    place.book("books/sf/dune.epub", "Dune", "Herbert, Frank", "<dc:publisher>Chilton</dc:publisher>");
    assert_eq!(scan(&mut library).changed, 1);
    drop(library);

    let library = place.open();
    let [book] = library.items() else { panic!("one item") };
    assert_eq!((book.id, book.title(), book.source(id::TITLE)), (item, "Dune (my copy)", Some(Source::Edit)));
    assert_eq!(book.value(id::RATING), &Value::Number(9.5));
    assert_eq!(book.value(id::PUBLISHER), &text("Chilton"));
    assert_eq!(book.files[0].path, place.path("books/sf/dune.epub"));
}

#[test]
fn copies_of_one_book_are_one_item() {
    let place = Place::new();
    let first = place.book("books/a.epub", "Solenoid", "Mircea Cărtărescu", "");
    fs::copy(&first, place.path("books/same bytes.epub")).unwrap();
    place.book("books/c.epub", "SOLENOID ", "Mircea Cărtărescu", "<dc:publisher>Deep Vellum</dc:publisher>");
    place.book("books/d.epub", "Another edition", "M. C.", "<dc:identifier>9781646052028</dc:identifier>");
    place.book("books/e.epub", "Renamed edition", "M. C.", "<dc:identifier>urn:isbn:9781646052028</dc:identifier>");
    place.book("books/f.epub", "Solenoid", "Someone Else", "");
    let mut library = place.library();
    let counts: Vec<(&str, usize)> = library.items().iter().map(|i| (i.title(), i.files.len())).collect();
    assert_eq!(counts, [("Another edition", 2), ("Solenoid", 3), ("Solenoid", 1)]);

    // Joining them can be undone, and a later scan leaves it that way.
    let solenoid = library.items()[1].clone();
    let alone = library.split(solenoid.files[1].id).unwrap();
    assert_eq!(scan(&mut library), Report::default());
    assert_eq!(library.item(solenoid.id).unwrap().files.len(), 2);
    library.set(alone, &id::STATUS.into(), &["Reading".into()]).unwrap();
    let undo = library.merge(solenoid.id, alone).unwrap();
    library.unmerge(&undo).unwrap();
    let (kept, back) = (library.item(solenoid.id).unwrap(), library.item(alone).unwrap());
    assert_eq!((kept.files.len(), kept.value(id::STATUS)), (2, &Value::None));
    assert_eq!((back.files.len(), back.value(id::STATUS)), (1, &text("Reading")));
    assert_eq!(library.look_alikes(back).iter().map(|i| i.id).collect::<Vec<_>>(), [solenoid.id]);
    library.merge(solenoid.id, alone).unwrap();
    assert!(library.unmerge(&undo).is_ok(), "however often");
    library.merge(solenoid.id, alone).unwrap();
    let merged = library.item(solenoid.id).unwrap();
    assert_eq!((merged.files.len(), merged.value(id::STATUS)), (3, &text("Reading")));
    assert!(library.item(alone).is_none());
}

#[test]
fn what_is_gone_is_marked_missing_and_what_cannot_be_reached_is_not() {
    let place = Place::new();
    let first = place.book("books/a.epub", "A", "X", "");
    place.book("books/b.epub", "B", "X", "");
    let mut library = place.library();
    fs::remove_file(&first).unwrap();
    assert_eq!(scan(&mut library).missing, 1);
    assert_eq!(scan(&mut library).missing, 0, "said once");
    assert_eq!(titles(&library), ["A", "B"]);
    assert_eq!(library.items().iter().map(Item::is_available).collect::<Vec<_>>(), [false, true]);

    // The drive is unplugged.
    rename(&place.path("books"), &place.path("elsewhere"));
    let report = scan(&mut library);
    assert_eq!((report.missing, report.problems.len()), (0, 1));
    assert!(!library.roots()[0].is_reachable());
    assert!(library.items()[1].is_available());

    // And its folder is somewhere else now.
    library.move_root(library.roots()[0].id, &place.path("elsewhere")).unwrap();
    place.book("elsewhere/a.epub", "A", "X", "");
    assert_eq!(scan(&mut library).added, 0);
    assert!(library.items().iter().all(Item::is_available), "the file came back");
}

#[test]
fn a_removed_folder_comes_back_with_its_edits() {
    let place = Place::new();
    place.book("books/sf/a.epub", "A", "X", "");
    place.book("books/b.epub", "B", "X", "");
    let mut library = place.library();
    let a = library.items()[0].id;
    library.set(a, &id::GENRE.into(), &["SF".into()]).unwrap();
    library.remove_root(library.roots()[0].id).unwrap();
    assert!(library.items().is_empty() && library.roots().is_empty());

    // Only part of it.
    library.add_root(&place.path("books/sf")).unwrap();
    scan(&mut library);
    assert_eq!((titles(&library), library.items()[0].id), (vec!["A"], a));

    // A folder that holds one in the library takes its place.
    library.add_root(&place.path("books")).unwrap();
    assert_eq!(library.roots().len(), 1);
    assert!(library.add_root(&place.path("books/sf")).is_err());
    let report = scan(&mut library);
    assert_eq!((report.added, titles(&library)), (0, vec!["A", "B"]));
    assert_eq!(library.item(a).unwrap().value(id::GENRE), &Value::List(vec!["SF".into()]));
}

#[test]
fn a_file_that_cannot_be_read_is_kept_and_reported_once() {
    let place = Place::new();
    fs::create_dir_all(place.path("books")).unwrap();
    fs::write(place.path("books/Broken_Book.epub"), "not a zip").unwrap();
    let mut library = place.open();
    library.add_root(&place.path("books")).unwrap();
    let report = scan(&mut library);
    assert_eq!((report.added, report.problems.len()), (1, 1));
    assert_eq!(titles(&library), ["Broken Book"]);
    assert_eq!(library.items()[0].source(id::TITLE), Some(Source::Name));
    assert!(scan(&mut library).problems.is_empty());
}

#[test]
fn a_lost_cache_is_read_again_and_nothing_else_is_lost() {
    let place = Place::new();
    place.book("books/a.epub", "A", "X", "");
    let mut library = place.library();
    let item = library.items()[0].id;
    library.set(item, &id::STATUS.into(), &["Done".into()]).unwrap();
    drop(library);
    for file in ["cache.db-wal", "cache.db-shm"] {
        let _ = fs::remove_file(place.path("data").join(file));
    }
    fs::write(place.path("data/cache.db"), "this isn't a database, whatever its name says").unwrap();
    let mut library = place.open();
    assert_eq!((library.items()[0].title(), library.items()[0].value(id::STATUS)), ("a", &text("Done")));
    assert_eq!(scan(&mut library), Report::default());
    assert_eq!(library.items()[0].title(), "A");
}

#[test]
fn properties_people_make_work_like_the_others() {
    let place = Place::new();
    place.book("books/a.epub", "A", "X", "<dc:subject>Sci-Fi</dc:subject>");
    place.book("books/b.epub", "B", "Y", "<dc:subject>SF</dc:subject><dc:subject>Sci-fi</dc:subject>");
    let mut library = place.library();
    let [a, b] = [library.items()[0].id, library.items()[1].id];
    for bad in ["", " title ", "x\ny"] {
        assert!(library.define(bad, Kind::Text, &[]).is_err(), "{bad:?}");
    }
    assert!(library.define("Length", Kind::Duration, &[]).is_err());
    let mood = library.define("Mood", Kind::List, &[ItemType::Book]).unwrap();
    library.set(a, &mood, &["Calm".into(), "warm".into(), "WARM".into()]).unwrap();
    library.set(b, &mood, &["calm".into()]).unwrap();
    assert_eq!(library.item(a).unwrap().value(mood.as_str()).texts(), ["Calm", "warm"]);
    assert_eq!(library.item(b).unwrap().value(mood.as_str()).texts(), ["Calm"], "spelled as it already is");
    assert!(library.set(a, &id::SIZE.into(), &["1".into()]).is_err());
    assert!(library.set(a, &id::RATING.into(), &["good".into()]).is_err());

    let mut view = View::new("Calm", [ItemType::Book]);
    let condition =
        |p: &PropertyId, op, value: &str| Node::Condition(Condition { property: p.clone(), op, value: value.into() });
    view.filter.children = vec![condition(&mood, Operator::Has, "calm"), condition(&mood, Operator::Contains, "cal")];
    library.save_view(view.clone()).unwrap();
    assert_eq!(library.rename_value(&mood, "calm", "Still").unwrap().items, 2);
    let shown = |library: &Library| {
        let view = library.views().last().unwrap();
        evaluate(view, library.catalog(), library.items(), "").order.len()
    };
    assert_eq!(shown(&library), 0, "`contains` still searches for those letters");
    let mut saved = library.views().last().unwrap().clone();
    assert_eq!(saved.filter.children[0], condition(&mood, Operator::Has, "Still"));
    saved.filter.children.pop();
    library.save_view(saved).unwrap();
    assert_eq!(shown(&library), 2);

    // What files say can be renamed too, and two names for one thing become one.
    assert_eq!(library.rename_value(&id::GENRE.into(), "sci-fi", "SF").unwrap().items, 2);
    assert_eq!(library.item(b).unwrap().value(id::GENRE).texts(), ["SF"]);
    library.reset(b, &id::GENRE.into()).unwrap();
    assert_eq!(library.item(b).unwrap().value(id::GENRE).texts(), ["SF", "Sci-fi"]);

    assert!(library.delete_property(&mood).is_err(), "a view uses it");
    library.delete_view(view.id).unwrap();
    assert!(library.delete_property(&mood).is_err(), "items have it");
    library.reset(a, &mood).unwrap();
    library.reset(b, &mood).unwrap();
    library.rename_property(&mood, "Feeling").unwrap();
    assert!(library.rename_property(&id::TITLE.into(), "Name").is_err());
    library.delete_property(&mood).unwrap();
    drop(library);
    let library = place.open();
    assert!(library.catalog().get(&mood).is_none());
    assert_eq!(library.views().iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Everything", "Books", "Movies"]);
}

#[test]
fn a_backup_is_made_a_day_with_a_copy_anything_can_read() {
    let place = Place::new();
    place.book("books/a.epub", "A", "X", "");
    let mut library = place.library();
    let item = library.items()[0].id;
    library.set(item, &id::RATING.into(), &["8".into()]).unwrap();
    drop(library);
    assert!(!place.path("data/backups").exists(), "nothing to back up the first time");
    fs::create_dir_all(place.path("data/backups")).unwrap();
    for day in 1..=9 {
        fs::write(place.path(&format!("data/backups/library-2020-01-0{day}.db")), "").unwrap();
    }
    drop(place.open());
    drop(place.open());
    let copies = || {
        fs::read_dir(place.path("data/backups"))
            .unwrap()
            .filter(|e| e.as_ref().unwrap().path().extension() == Some("db".as_ref()))
    };
    assert_eq!(copies().count(), 7);
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(place.path("data/backups/library.json")).unwrap()).unwrap();
    assert_eq!(json["items"][0]["values"]["rating"], "8");
    assert_eq!(json["items"][0]["values"]["author"][0], "X");
    assert_eq!(json["items"][0]["edited"][0], "rating");
    assert_eq!(json["views"].as_array().unwrap().len(), 3);
}

#[test]
fn a_library_from_the_first_version_is_copied_then_upgraded() {
    let place = Place::new();
    fs::create_dir_all(place.path("data")).unwrap();
    let db = Connection::open(place.path("data/library.db")).unwrap();
    db.execute_batch(schema::V1).unwrap();
    for name in ["One", "Two"] {
        let view = View::new(name, []);
        db.execute(
            "INSERT INTO views(id, body) VALUES (?,?)",
            params![view.id.0.to_string(), serde_json::to_string(&view).unwrap()],
        )
        .unwrap();
    }
    drop(db);
    let mut library = place.open();
    let names = |l: &Library| l.views().iter().map(|v| v.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&library), ["One", "Two"]);
    let copies: Vec<PathBuf> = fs::read_dir(place.path("data/backups")).unwrap().map(|e| e.unwrap().path()).collect();
    let before = copies.iter().find(|p| p.to_string_lossy().contains("before-version-8")).expect("a copy");
    let version: i64 = Connection::open(before).unwrap().query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
    assert_eq!(version, 1);

    let second = library.views()[1].id;
    library.order_views(&[second]).unwrap();
    library.save_view(View::new("Three", [])).unwrap();
    drop(library);
    assert_eq!(names(&place.open()), ["Two", "One", "Three"]);
}

/// A film as TMDB would describe it.
fn film(id: u64, title: &str, director: &str) -> Film {
    let credit = Credit { person: 5, name: director.into(), role: Role::Director, character: None, picture: None };
    Film {
        id,
        title: title.into(),
        original_title: title.into(),
        released: Some("1985-01-30".into()),
        poster: Some(format!("/{id}.jpg")),
        credits: vec![credit],
        has_faces: true,
        ..Film::default()
    }
}

/// A library with a film called "Taipei Story" and one called "Mahjong".
fn films(place: &Place) -> Library {
    fs::create_dir_all(place.path("books")).unwrap();
    fs::write(place.path("books/Taipei Story (1986).mkv"), "a").unwrap();
    fs::write(place.path("books/Mahjong (Ed Yang, 1996).mkv"), "b").unwrap();
    place.library()
}

fn lookup(library: &Library, title: &str) -> Lookup {
    library.due().unwrap().into_iter().find(|l| l.title == title).unwrap_or_else(|| panic!("{title} isn't due"))
}

#[test]
fn a_match_fills_in_under_what_was_typed_and_over_what_the_file_says() {
    let place = Place::new();
    let mut library = films(&place);
    let mine = lookup(&library, "Taipei Story");
    assert_eq!((mine.year, mine.places[0].as_str()), (Some(1986), "Taipei Story (1986).mkv"));
    library.set(mine.item, &id::GENRE.into(), &["Mine".into()]).unwrap();
    let mut found = film(77, "Taipei Story", "Edward Yang");
    found.genres = vec!["Drama".into()];
    library.answer(&[(mine.clone(), Answer::Sure(Box::new(found)))]).unwrap();

    drop(library);
    let library = place.open();
    let item = library.item(mine.item).unwrap();
    assert_eq!((item.value(id::YEAR), item.source(id::YEAR)), (&Value::Number(1985.0), Some(Source::Online)));
    assert_eq!(item.value(id::DIRECTOR), &Value::List(vec!["Edward Yang".into()]));
    assert_eq!(item.value(id::GENRE), &Value::List(vec!["Mine".into()]));
    assert_eq!(item.unedited(id::GENRE), Some((Source::Online, &Value::List(vec!["Drama".into()]))));
    assert_eq!((item.value(id::MATCH), item.value(id::TMDB)), (&text("Matched"), &text("77")));
    assert_eq!(library.due().unwrap().iter().map(|l| l.title.as_str()).collect::<Vec<_>>(), ["Mahjong"]);
    let json = library.export().unwrap();
    assert!(json["items"].as_array().unwrap().iter().any(|i| i["film"] == "https://www.themoviedb.org/movie/77"));
}

#[test]
fn a_film_goes_by_either_title_and_is_found_by_both() {
    let place = Place::new();
    let mut library = films(&place);
    let mine = lookup(&library, "Taipei Story");
    let found = Film { original_title: "Qing mei zhu ma".into(), ..film(77, "Taipei Story", "Edward Yang") };
    library.answer(&[(mine.clone(), Answer::Sure(Box::new(found)))]).unwrap();
    let title = |l: &Library| l.item(mine.item).unwrap().title().to_owned();
    let is_found = |l: &Library, word: &str| l.item(mine.item).unwrap().matches(l.catalog(), &[], &[word.into()]);
    assert_eq!(title(&library), "Taipei Story");
    assert!(is_found(&library, "taipei") && is_found(&library, "qing"));
    library.set_titles(Titles::Original).unwrap();
    assert_eq!((title(&library), titles(&library)), ("Qing mei zhu ma".into(), vec!["Mahjong", "Qing mei zhu ma"]));
    assert!(is_found(&library, "taipei") && is_found(&library, "qing"));
    library.set(mine.item, &id::TITLE.into(), &["Mine".into()]).unwrap();
    assert_eq!(title(&library), "Mine");
}

#[test]
fn what_a_person_says_about_a_match_stays() {
    let place = Place::new();
    let mut library = films(&place);
    let mine = lookup(&library, "Mahjong");
    let (a, b) = (film(1, "Mahjong", "Edward Yang"), film(2, "Mahjong", "Someone"));
    library.answer(&[(mine.clone(), Answer::Unsure(vec![a.clone(), b.clone()]))]).unwrap();
    let matched = |l: &Library| l.item(mine.item).unwrap().matched.clone();
    let Match::Unsure(offered) = matched(&library) else { panic!("{:?}", matched(&library)) };
    assert_eq!(offered.iter().map(|f| f.id).collect::<Vec<_>>(), [1, 2]);
    assert!(library.item(mine.item).unwrap().value(id::TMDB).is_none());

    library.choose(mine.item, &b).unwrap();
    // An answer to what was asked before that.
    library.answer(&[(mine.clone(), Answer::Sure(Box::new(a.clone())))]).unwrap();
    assert_eq!(matched(&library), Match::Film { film: b.clone().into(), chosen: true });
    // Fetched again.
    let again = Lookup { known: Some(2), ..mine.clone() };
    library.answer(&[(again.clone(), Answer::Sure(Box::new(b.clone())))]).unwrap();
    assert!(matches!(matched(&library), Match::Film { chosen: true, .. }));
    // TMDB has dropped it.
    library.answer(&[(again, Answer::Nothing)]).unwrap();
    assert_eq!(matched(&library), Match::NotFound);

    library.refuse(mine.item).unwrap();
    library.answer(&[(mine.clone(), Answer::Sure(Box::new(a)))]).unwrap();
    assert_eq!(matched(&library), Match::Refused);
    assert!(library.due().unwrap().iter().all(|l| l.item != mine.item));
    library.forget_match(mine.item).unwrap();
    assert_eq!(lookup(&library, "Mahjong"), mine);
}

#[test]
fn films_are_fetched_again_before_they_have_to_go() {
    const DAY: i64 = 86_400;
    let place = Place::new();
    let mut library = films(&place);
    let now = unix_now();
    let (story, mahjong) = (lookup(&library, "Taipei Story"), lookup(&library, "Mahjong"));
    let story_film = Answer::Sure(Box::new(film(77, "Taipei Story", "Edward Yang")));
    library.answer_at(&[(story.clone(), story_film), (mahjong.clone(), Answer::Nothing)], now - 170 * DAY).unwrap();
    let due = |l: &Library, days: i64| {
        l.due_at(now - 170 * DAY + days * DAY).unwrap().into_iter().map(|l| (l.title, l.known)).collect::<Vec<_>>()
    };
    assert_eq!(due(&library, 20), []);
    assert_eq!(due(&library, 40), [("Mahjong".to_owned(), None)], "it may have been added since");
    assert_eq!(due(&library, 160)[1], ("Taipei Story".to_owned(), Some(77)));
    // A better title is worth asking about at once.
    library.set(mahjong.item, &id::TITLE.into(), &["Ma jiang".into()]).unwrap();
    assert_eq!(due(&library, 1), [("Ma jiang".to_owned(), None)]);

    // Too old to keep: the match stays, what TMDB said doesn't.
    library
        .answer_at(&[(story.clone(), Answer::Sure(Box::new(film(77, "Taipei Story", "Edward Yang"))))], now - 181 * DAY)
        .unwrap();
    drop(library);
    let library = place.open();
    let item = library.item(story.item).unwrap();
    assert_eq!((item.title(), item.value(id::TMDB)), ("Taipei Story", &text("77")));
    assert_eq!((item.value(id::YEAR), item.value(id::DIRECTOR)), (&Value::Number(1986.0), &Value::None));
    assert_eq!(lookup(&library, "Taipei Story").known, Some(77));
}

#[test]
fn openings_are_kept_and_can_be_forgotten() {
    let place = Place::new();
    let mut library = films(&place);
    let (story, mahjong) = (lookup(&library, "Taipei Story").item, lookup(&library, "Mahjong").item);
    let opened = |l: &Library, id| l.item(id).and_then(|i| i.opened);
    assert_eq!(opened(&library, story), None);
    library.mark_opened_at(story, 1_700_000_000).unwrap();
    library.mark_opened_at(story, 1_600_000_000).unwrap();
    library.mark_opened_at(mahjong, 1_650_000_000).unwrap();
    drop(library);
    let mut library = place.open();
    assert_eq!((opened(&library, story), opened(&library, mahjong)), (Some(1_700_000_000), Some(1_650_000_000)));
    assert!(matches!(library.item(story).unwrap().value(id::OPENED), Value::Date(_)));
    library.merge(mahjong, story).unwrap();
    assert_eq!(opened(&library, mahjong), Some(1_700_000_000), "it comes with what it's merged into");
    library.forget_openings(mahjong).unwrap();
    assert_eq!(opened(&library, mahjong), None);
    assert!(library.item(mahjong).unwrap().value(id::OPENED).is_none());
}

/// A CBZ of blank pages.
#[test]
fn a_book_is_heard_from_where_it_was_left() {
    let place = Place::new();
    let folder = place.path("books/Audiobooks/Frank Herbert - Dune");
    fs::create_dir_all(&folder).unwrap();
    for (n, seconds) in [(1, 60), (2, 40), (3, 100)] {
        // Silence, at a byte a sample and 100 samples a second.
        let count: u32 = seconds * 100;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + count).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0\x64\0\0\0\x64\0\0\0\x01\0\x08\0data");
        wav.extend(count.to_le_bytes());
        wav.resize(wav.len() + count as usize, 128 + n as u8);
        fs::write(folder.join(format!("0{n} - Part {n}.wav")), wav).unwrap();
    }
    let mut library = place.library();
    let book = |l: &Library| l.items()[0].clone();
    assert_eq!((library.items().len(), book(&library).item_type), (1, ItemType::Audiobook));
    let parts: Vec<_> = book(&library).played().iter().map(|f| (f.id, f.seconds)).collect();
    assert_eq!(parts.iter().map(|(_, s)| *s).collect::<Vec<_>>(), [Some(60.0), Some(40.0), Some(100.0)]);
    assert!(book(&library).keeps_place() && book(&library).place.is_none());

    library.set_place(crate::item::Place { file: parts[2].0, at: 50.0 }).unwrap();
    library.set_place(crate::item::Place { file: parts[1].0, at: 10.5 }).unwrap();
    let mut library = {
        drop(library);
        place.open()
    };
    let left = book(&library).place.unwrap();
    assert_eq!((left.file, left.at), (parts[1].0, 10.5), "one place, the last");
    assert_eq!(book(&library).heard(left), Some((70.5, 200.0)));
    assert_eq!(book(&library).value(id::PROGRESS), &Value::Number(35.0));
    let json = fs::read_to_string(place.path("data/backups/library.json"));
    assert!(json.is_ok_and(|j| j.contains("02 - Part 2.wav")));

    // It's still there when the file has moved, and goes with a part that gets its own page.
    let moved = place.path("books/Audiobooks/Dune");
    rename(&folder, &moved);
    scan(&mut library);
    assert_eq!(book(&library).place, Some(left));
    let item = book(&library).id;
    library.forget_place(item).unwrap();
    assert!(book(&library).place.is_none() && book(&library).value(id::PROGRESS).is_none());
}

#[test]
fn a_book_is_read_on_from_its_words() {
    let place = Place::new();
    place.book("books/Dune.epub", "Dune", "Frank Herbert", "");
    let mut library = place.library();
    let file = library.items()[0].files[0].id;
    assert_eq!(library.words_at_place(file).unwrap(), None);
    let at = crate::item::Place { file, at: 0.387 };
    library.set_place_in_text(at, r#"{"spine":4}"#).unwrap();
    let library = {
        drop(library);
        place.open()
    };
    let book = &library.items()[0];
    assert_eq!((book.place, book.progress()), (Some(at), Some(0.387)));
    assert_eq!(book.value(id::PROGRESS), &Value::Number(38.0));
    assert_eq!(library.words_at_place(file).unwrap().as_deref(), Some(r#"{"spine":4}"#));
}

fn comic(place: &Place, path: &str, pages: usize) {
    let full = place.path(path);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    let mut zip = zip::ZipWriter::new(fs::File::create(&full).unwrap());
    let mut picture = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(20, 30).write_to(&mut picture, image::ImageFormat::Png).unwrap();
    for n in 0..pages {
        // Text comes in too, so no two files are the same.
        zip.start_file(format!("{path}/{n:03}.png"), zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(picture.get_ref()).unwrap();
    }
    zip.finish().unwrap();
}

fn find<'a>(library: &'a Library, title: &str) -> &'a Item {
    library.items().iter().find(|i| i.title() == title).unwrap_or_else(|| panic!("no {title} in {:?}", titles(library)))
}

fn children(library: &Library, series: &str) -> Vec<String> {
    library.children(find(library, series)).map(|i| i.title().to_owned()).collect()
}

#[test]
fn volumes_are_gathered_into_their_series() {
    let place = Place::new();
    for (n, pages) in [(10, 3), (1, 2), (2, 4)] {
        comic(&place, &format!("books/20th Century Boys/20th Century Boys, v{n:02} (2000) [X].cbz"), pages);
    }
    comic(&place, "books/21st Century Boys v01, (2007) [X].cbz", 1);
    comic(&place, "books/Blankets (2003).cbz", 5);
    let mut library = place.library();
    let series = find(&library, "20th Century Boys");
    let volumes = ["20th Century Boys vol. 1", "20th Century Boys vol. 2", "20th Century Boys vol. 10"];
    assert_eq!(children(&library, "20th Century Boys"), volumes, "in number order");
    assert_eq!((series.item_type, series.value(id::PARTS)), (ItemType::Comic, &Value::Number(3.0)));
    assert_eq!((series.value(id::PAGES), series.value(id::YEAR)), (&Value::Number(9.0), &Value::Number(2000.0)));
    assert!(series.files.is_empty() && library.is_available(series));
    assert!(!find(&library, "Blankets").is_series(), "it's whole by itself");
    let art = library.artwork().unwrap();
    assert!(art.get(find(&library, volumes[0]).main_file().unwrap()).unwrap().is_some());

    // Only the series are listed, unless volumes are asked for. Its first comics made a view.
    let listed = |l: &Library, view: &View| {
        let found = evaluate(view, l.catalog(), l.items(), "");
        found.order.iter().map(|&n| l.items()[n].title().to_owned()).collect::<Vec<_>>()
    };
    let everything = ["20th Century Boys", "21st Century Boys", "Blankets"];
    assert_eq!(listed(&library, &View::new("All", [])), everything);
    assert_eq!(listed(&library, &View::new("Volumes", [ItemType::Volume])).len(), 4);
    let views: Vec<&str> = library.views().iter().map(|v| v.name.as_str()).collect();
    assert_eq!(views, ["Everything", "Books", "Movies", "Comics"]);
    assert_eq!(listed(&library, &library.views()[3]), everything);

    // It's one of its own: what's typed on it stays, and another volume finds it by either name.
    let id = series.id;
    library.set(id, &id::TITLE.into(), &["20-seiki Shōnen".into()]).unwrap();
    library.set(id, &id::RATING.into(), &["9".into()]).unwrap();
    comic(&place, "books/20th Century Boys, v03 (2000) [X].cbz", 6);
    scan(&mut library);
    drop(library);
    let library = place.open();
    let series = library.item(id).unwrap();
    assert_eq!((series.title(), series.value(id::RATING)), ("20-seiki Shōnen", &Value::Number(9.0)));
    assert_eq!(series.children.len(), 4);
    assert_eq!(library.item(series.children[2]).unwrap().value(id::SERIES), &text("20-seiki Shōnen"));
    assert_eq!(library.views().len(), 4, "a view is only made for the first");
}

#[test]
fn a_volume_goes_to_the_series_someone_gives_it() {
    let place = Place::new();
    comic(&place, "books/Monster v01.cbz", 1);
    comic(&place, "books/Monster v02.cbz", 2);
    comic(&place, "books/Pluto v01.cbz", 3);
    let mut library = place.library();
    let stray = find(&library, "Monster vol. 2").id;
    library.set(stray, &id::SERIES.into(), &["pluto".into()]).unwrap();
    assert_eq!(children(&library, "Pluto"), ["Pluto vol. 1", "Monster vol. 2"]);
    assert_eq!(children(&library, "Monster"), ["Monster vol. 1"]);
    library.reset(stray, &id::SERIES.into()).unwrap();
    assert_eq!(children(&library, "Monster").len(), 2);
    let (pluto, monster) = (find(&library, "Pluto").id, find(&library, "Monster").id);
    library.merge(monster, pluto).unwrap();
    assert_eq!(children(&library, "Monster").len(), 3);
    library.set_type(stray, ItemType::Book).unwrap();
    assert!(library.item(stray).unwrap().parent.is_none());
}

#[test]
fn a_series_is_as_far_along_as_its_parts() {
    let place = Place::new();
    (1..=4).for_each(|n| comic(&place, &format!("books/Monster v0{n}.cbz"), n));
    let mut library = place.library();
    let ids: Vec<ItemId> = library.children(find(&library, "Monster")).map(|i| i.id).collect();
    let status = |l: &Library| find(l, "Monster").value(id::STATUS).clone();
    let next = |l: &Library| l.next_in(find(l, "Monster")).map(|i| i.id);
    assert_eq!((status(&library), next(&library)), (Value::None, Some(ids[0])));
    library.change(&ids[1..2], &id::STATUS.into(), Change::Set(&["Finished".into()])).unwrap();
    assert_eq!((status(&library), next(&library)), (text("In progress"), Some(ids[2])), "on from the last one");
    library.change(&ids[2..4], &id::STATUS.into(), Change::Set(&["finished".into()])).unwrap();
    assert_eq!(next(&library), Some(ids[0]), "what was skipped");
    library.mark_opened(ids[0]).unwrap();
    library.change(&ids[..1], &id::STATUS.into(), Change::Set(&["Finished".into()])).unwrap();
    let series = find(&library, "Monster");
    assert_eq!((status(&library), next(&library)), (text("Finished"), None));
    assert_eq!((series.value(id::PARTS_FINISHED), series.opened.is_some()), (&Value::Number(4.0), true));
    library.change(&ids, &id::STATUS.into(), Change::Reset).unwrap();
    assert_eq!(status(&library), Value::None);
}

#[test]
fn a_matched_show_names_its_episodes() {
    let place = Place::new();
    fs::create_dir_all(place.path("books")).unwrap();
    for n in ["S01E02", "S01E01", "S02E01"] {
        fs::write(place.path(&format!("books/Blossoms.Shanghai.{n}.1080p.mkv")), n).unwrap();
    }
    let mut library = place.library();
    let show = lookup(&library, "Blossoms Shanghai");
    assert_eq!((show.kind, show.episodes.clone()), (ItemType::Show, vec![(Some(1), 1), (Some(1), 2), (Some(2), 1)]));
    let aired = |n: u32, title: &str| Aired {
        number: n,
        title: title.into(),
        still: Some(format!("/{n}.jpg")),
        ..Aired::default()
    };
    let season = |number, episodes| Season { number, count: 2, episodes };
    let mut found = film(7, "Blossoms Shanghai", "Nobody");
    (found.work, found.original_title) = (Work::Show, "繁花".into());
    found.seasons = vec![season(1, Some(vec![aired(1, "Episode 1"), aired(2, "The Hotel")])), season(2, None)];
    library.answer(&[(show.clone(), Answer::Sure(Box::new(found.clone())))]).unwrap();
    assert_eq!(
        children(&library, "Blossoms Shanghai"),
        ["Blossoms Shanghai S01E01", "The Hotel", "Blossoms Shanghai S02E01"]
    );
    let hotel = find(&library, "The Hotel");
    assert_eq!((hotel.still.as_deref(), hotel.source(id::TITLE)), (Some("/2.jpg"), Some(Source::Online)));
    assert!(find(&library, "Blossoms Shanghai").film().is_some_and(|f| f.work == Work::Show));
    assert_eq!(lookup(&library, "Blossoms Shanghai").known, Some(7), "its second season hasn't been fetched");
    found.seasons[1].episodes = Some(vec![aired(1, "Back")]);
    library.answer(&[(Lookup { known: Some(7), ..show.clone() }, Answer::Sure(Box::new(found)))]).unwrap();
    assert!(library.due().unwrap().is_empty());
    assert!(library.choose(show.item, &film(8, "A Film", "Someone")).is_err());
    library.set_titles(Titles::Original).unwrap();
    assert_eq!(children(&library, "繁花").len(), 3);
}

#[test]
fn covers_are_found_however_a_book_names_them() {
    let place = Place::new();
    let mut picture = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(20, 30).write_to(&mut picture, image::ImageFormat::Png).unwrap();
    let item =
        |id: &str, href: &str, more: &str| format!(r#"<item id="{id}" href="{href}" media-type="image/png" {more}/>"#);
    for (name, extra, manifest, found) in [
        ("epub3", "", item("a1", "p1.png", r#"properties="cover-image""#), true),
        ("epub2", r#"<meta name="cover" content="a1"/>"#, item("a1", "p1.png", ""), true),
        ("by-path", r#"<meta name="cover" content="p1.png"/>"#, item("a1", "p1.png", ""), true),
        ("by-id", "", item("coverimagestandard", "p1.png", ""), true),
        ("none", "", item("a1", "p1.png", ""), false),
    ] {
        let path = format!("books/{name}.epub");
        place.package(&path, name, "X", extra, &manifest, &[("p1.png", picture.get_ref())]);
        let mut library = place.open();
        library.add_root(&place.path("books")).unwrap();
        scan(&mut library);
        let item = library.items().iter().find(|i| i.title() == name).unwrap();
        assert_eq!(library.artwork().unwrap().get(item.main_file().unwrap()).unwrap().is_some(), found, "{name}");
    }
}

#[test]
fn a_book_has_a_cover_that_is_read_once() {
    let place = Place::new();
    place.book("books/a.epub", "A", "X", "");
    let library = place.library();
    let file = library.items()[0].main_file().unwrap();
    assert_eq!(library.artwork().unwrap().get(file).unwrap(), None, "it has no cover");
    library.cache.execute("UPDATE artwork SET image = x'00'", []).unwrap();
    assert_eq!(library.artwork().unwrap().get(file).unwrap(), Some(vec![0]), "it isn't looked for again");
}

#[test]
fn values_in_use_are_offered_most_used_first() {
    let place = Place::new();
    for (title, tags) in [("A", ["SF", "Horror"]), ("B", ["sf", "Drama"])] {
        let extra = tags.map(|t| format!("<dc:subject>{t}</dc:subject>")).concat();
        place.book(&format!("books/{title}.epub"), title, "X", &extra);
    }
    let mut library = place.library();
    assert_eq!(library.choices(&id::GENRE.into()), ["SF", "Drama", "Horror"]);
    let item = library.items()[0].id;
    library.set(item, &id::STATUS.into(), &["finished".into()]).unwrap();
    assert_eq!(library.choices(&id::STATUS.into()), ["finished", "Planned", "In progress", "Dropped"]);
    assert!(library.choices(&id::RATING.into()).is_empty());
}

#[test]
fn a_library_from_a_newer_version_is_left_alone() {
    let place = Place::new();
    drop(place.library());
    let db = Connection::open(place.path("data/library.db")).unwrap();
    db.pragma_update(None, "user_version", 99).unwrap();
    assert!(Library::open(&place.path("data")).is_err());
}

#[test]
fn many_items_change_at_once_and_back() {
    let place = Place::new();
    place.book("books/a.epub", "A", "X", "<dc:subject>Essays</dc:subject><dc:subject>Art</dc:subject>");
    place.book("books/b.epub", "B", "Y", "<dc:subject>essays</dc:subject>");
    place.book("books/c.epub", "C", "Z", "");
    let mut library = place.library();
    let ids: Vec<ItemId> = library.items().iter().map(|i| i.id).collect();
    let genre: PropertyId = id::GENRE.into();
    let all = |l: &Library| -> Vec<Vec<String>> {
        ids.iter().map(|i| l.item(*i).unwrap().value(id::GENRE).texts().to_vec()).collect()
    };
    let before = all(&library);

    // Only what has to change does, and an edit from before comes back as it was.
    library.set(ids[2], &genre, &["Poetry".into()]).unwrap();
    let added = library.change(&ids, &genre, Change::Add("ESSAYS")).unwrap();
    assert_eq!((added.items, &all(&library)[2][..]), (1, &["Poetry".to_owned(), "Essays".to_owned()][..]));
    let removed = library.change(&ids, &genre, Change::Remove("essays")).unwrap();
    assert_eq!((removed.items, all(&library)), (3, vec![vec!["Art".into()], vec![], vec!["Poetry".into()]]));
    let set = library.change(&ids, &genre, Change::Set(&["Art".into()])).unwrap();
    assert_eq!((set.items, library.values(&genre)), (2, vec![("Art".into(), 3)]));
    for step in [set, removed, added] {
        library.undo(&step).unwrap();
    }
    assert_eq!(all(&library)[2], ["Poetry"]);
    let reset = library.change(&ids, &genre, Change::Reset).unwrap();
    assert_eq!((reset.items, all(&library)), (1, before));
    assert!(library.items().iter().all(|i| i.edited.is_empty()));

    let emptied = library.change(&ids, &genre, Change::Set(&[])).unwrap();
    assert_eq!((emptied.items, library.values(&genre)), (2, vec![]));
    library.undo(&emptied).unwrap();
    assert_eq!(library.values(&genre), [("Art".into(), 1), ("Essays".into(), 2)]);
    assert!(library.change(&ids, &id::RATING.into(), Change::Set(&["good".into()])).is_err());
    assert!(library.change(&ids, &id::STATUS.into(), Change::Add("Finished")).is_err(), "it holds one");

    let renamed = library.rename_value(&genre, "Essays", "Art").unwrap();
    assert_eq!((renamed.items, library.values(&genre)), (2, vec![("Art".into(), 2)]));
    library.undo(&renamed).unwrap();
    assert_eq!(library.values(&genre).len(), 2);
}

#[test]
fn a_propertys_kind_changes_with_its_values_and_filters() {
    let place = Place::new();
    ["a", "b", "c"].iter().for_each(|n| drop(place.book(&format!("books/{n}.epub"), n, n, "")));
    let mut library = place.library();
    let ids: Vec<ItemId> = library.items().iter().map(|i| i.id).collect();
    let mood = library.define("Mood", Kind::Text, &[]).unwrap();
    for (id, value) in ids.iter().zip(["calm, sad", "7", "calm"]) {
        library.set(*id, &mood, &[value.into()]).unwrap();
    }
    let mut view = View::new("Calm", []);
    view.filter.children =
        vec![Node::Condition(Condition { property: mood.clone(), op: Operator::Is, value: "calm".into() })];
    library.save_view(view).unwrap();
    let shown = |l: &Library| evaluate(l.views().last().unwrap(), l.catalog(), l.items(), "").order.len();
    assert_eq!(shown(&library), 1);

    let plan = library.plan_kind(&mood, Kind::Number).unwrap();
    assert_eq!((plan.same, plan.changed.len(), plan.hidden), (1, 0, vec!["calm".into(), "calm, sad".into()]));
    let plan = library.plan_kind(&mood, Kind::List).unwrap();
    assert_eq!((plan.same, plan.changed), (2, vec![("calm, sad".into(), vec!["calm".into(), "sad".into()])]));

    let to_list = library.set_kind(&mood, Kind::List).unwrap();
    assert_eq!(library.item(ids[0]).unwrap().value(mood.as_str()).texts(), ["calm", "sad"]);
    assert_eq!(shown(&library), 2, "a list has what a text is");
    library.undo(&to_list).unwrap();
    assert_eq!((library.catalog().get(&mood).unwrap().kind, shown(&library)), (Kind::Text, 1));

    // Nothing is lost by going to a kind that can't hold it.
    library.set_kind(&mood, Kind::Number).unwrap();
    assert_eq!(library.item(ids[0]).unwrap().value(mood.as_str()), &Value::None);
    assert_eq!(library.item(ids[1]).unwrap().value(mood.as_str()), &Value::Number(7.0));
    library.set_kind(&mood, Kind::Text).unwrap();
    assert_eq!(library.item(ids[0]).unwrap().value(mood.as_str()), &text("calm, sad"));
    assert!(library.set_kind(&mood, Kind::Size).is_err());
    assert!(library.set_kind(&id::GENRE.into(), Kind::Text).is_err());
}

#[test]
fn songs_are_one_album_and_say_together_what_it_is() {
    use lofty::tag::ItemKey;

    use crate::extract::audio::tests::song;
    let place = Place::new();
    let add = |file: &str, title: &str, disc: &str, number: &str, genre: &str| {
        let tags = [
            (ItemKey::AlbumTitle, "Hiding Places"),
            (ItemKey::AlbumArtist, "billy woods"),
            (ItemKey::TrackTitle, title),
            (ItemKey::DiscNumber, disc),
            (ItemKey::TrackNumber, number),
            (ItemKey::Genre, genre),
            (ItemKey::RecordingDate, "2019-03-29"),
        ];
        song(&place.path(file), &tags);
    };
    add("books/disc 2/01.wav", "spongebob", "2", "1", "Hip Hop");
    add("books/disc 1/b.wav", "checkpoints", "1", "2", "Hip Hop, Experimental");
    add("books/disc 1/a.wav", "spider hole", "1", "1", "Hip Hop");
    song(&place.path("books/loose.wav"), &[(ItemKey::TrackTitle, "A memo")]);
    fs::write(place.path("books/disc 1/Digital Booklet.pdf"), "a booklet").unwrap();
    let mut library = place.library();
    let types = |l: &Library| l.items().iter().map(|i| (i.title().to_owned(), i.item_type)).collect::<Vec<_>>();
    assert_eq!(types(&library), [("Hiding Places".into(), ItemType::Album), ("A memo".into(), ItemType::Audio)]);
    let album = library.items()[0].clone();
    let titles = |i: &Item| i.tracks().iter().map(|f| f.track.as_ref().unwrap().title.clone()).collect::<Vec<_>>();
    assert_eq!(titles(&album), ["spider hole", "checkpoints", "spongebob"]);
    assert_eq!(album.value(id::GENRE).texts(), ["Hip Hop", "Experimental"], "all of theirs, once");
    assert_eq!((album.value(id::DURATION), album.value(id::TRACKS)), (&Value::Number(3.0), &Value::Number(3.0)));
    assert!(library.views().iter().any(|v| v.name == "Albums"));

    // A song that comes later joins it, and another copy of one adds nothing to its length.
    add("books/disc 2/02.wav", "a day in a week", "2", "2", "Hip Hop");
    add("books/more/02 again.wav", "a day in a week", "2", "2", "Hip Hop");
    assert_eq!(scan(&mut library).added, 0);
    let album = library.item(album.id).unwrap();
    assert_eq!((album.files.len(), titles(album).len(), album.value(id::DURATION)), (5, 4, &Value::Number(4.0)));

    // Its artist is an author once someone says it's a book.
    let album = album.id;
    library.set_type(album, ItemType::Audiobook).unwrap();
    assert_eq!(library.item(album).unwrap().value(id::AUTHOR).texts(), ["billy woods"]);
    assert_eq!(scan(&mut library), Report::default());
}

#[test]
fn a_game_is_listed_without_what_comes_with_it() {
    let place = Place::new();
    let files = [
        "books/ROMs/gba/Drill Dozer (USA).gba",
        "books/ROMs/gba/Drill Dozer (Europe).gba",
        "books/ROMs/gba/Drill Dozer (USA).sav",
        "books/ROMs/bios/gba_bios.gba",
        "books/ROMs/psvita/Demon Gaze [PCSB00460]/app/PCSB00460/sce_sys/param.sfo",
        "books/ROMs/psvita/Demon Gaze [PCSB00460]/app/PCSB00460/movie/opening.mp4",
        "books/ROMs/psvita/Demon Gaze [PCSB00460]/app/PCSB00460/bgm.mp3",
    ];
    for file in files {
        fs::create_dir_all(place.path(file).parent().unwrap()).unwrap();
        fs::write(place.path(file), file).unwrap();
    }
    let mut library = place.library();
    let games: Vec<_> = library
        .items()
        .iter()
        .map(|i| (i.title(), i.item_type, i.value(id::PLATFORM).texts()[0].as_str(), i.files.len()))
        .collect();
    assert_eq!(
        games,
        [("Demon Gaze", ItemType::Game, "PlayStation Vita", 1), ("Drill Dozer", ItemType::Game, "Game Boy Advance", 2)]
    );
    let folder = "books/ROMs/psvita/Demon Gaze [PCSB00460]/app/PCSB00460";
    let whole: usize = files.iter().filter(|f| f.starts_with(folder)).map(|f| f.len()).sum();
    assert_eq!(library.items()[0].files[0].size, whole as u64, "all of its folder");
    assert!(library.views().iter().any(|v| v.name == "Games"));
    assert_eq!(scan(&mut library), Report::default());
}

#[test]
fn everyone_is_one_person_whatever_they_did() {
    let place = Place::new();
    place.book("books/fish.epub", "Catching the Big Fish", "David Lynch", "");
    place.book("books/light.epub", "Color and Light in Nature", "David K. Lynch", "");
    place.book("books/inland.epub", "Inland", "david lynch", "");
    let mut library = place.library();
    let who = |l: &Library, name: &str| l.people().iter().find(|p| p.title() == name).cloned();
    let lynch = who(&library, "David Lynch").unwrap();
    assert_eq!((library.people().len(), lynch.value(id::WORKS)), (2, &Value::Number(2.0)));
    assert_eq!(lynch.value(id::ROLE).texts(), ["Author"]);
    let fish = lookup_id(&library, "Catching the Big Fish");
    assert_eq!(library.person(fish, "DAVID LYNCH").map(|p| p.id), Some(lynch.id));
    // Nobody is a thing, and nobody is listed among them.
    assert!(library.items().iter().all(|i| i.person.is_none()));
    let shown = |l: &Library, types: &[ItemType]| {
        evaluate(&View::new("A", types.to_vec()), l.catalog(), l.all(), "").order.len()
    };
    assert_eq!((shown(&library, &[]), shown(&library, &[ItemType::Person])), (3, 2));

    // What's said about someone is theirs, and only then are they stored.
    let stored = |l: &Library| -> i64 {
        l.db.query_row("SELECT count(*) FROM items WHERE type = 'person'", [], |r| r.get(0)).unwrap()
    };
    assert_eq!(stored(&library), 0);
    library.set(lynch.id, &id::RATING.into(), &["9".into()]).unwrap();
    let mood = library.define("Mood", Kind::Text, &[]).unwrap();
    library.change(&[lynch.id], &mood, Change::Set(&["dreamy".into()])).unwrap();
    assert_eq!((stored(&library), library.item(lynch.id).unwrap().value(mood.as_str())), (1, &text("dreamy")));
    assert_eq!(scan(&mut library), Report::default());
    assert_eq!(library.item(lynch.id).unwrap().value(id::RATING), &Value::Number(9.0));

    // A name that changes on a thing is someone else's.
    library.set(fish, &id::AUTHOR.into(), &["Somebody".into()]).unwrap();
    assert_eq!(library.item(lynch.id).unwrap().value(id::WORKS), &Value::Number(1.0));
    assert!(who(&library, "Somebody").is_some());
}

fn lookup_id(library: &Library, title: &str) -> ItemId {
    library.items().iter().find(|i| i.title() == title).unwrap().id
}

#[test]
fn names_are_joined_and_namesakes_set_apart() {
    let place = Place::new();
    place.book("books/a.epub", "Earthlings", "Sayaka Murata", "");
    place.book("books/b.epub", "Life Ceremony", "Sayaka Murata", "");
    place.book("books/c.epub", "Konbini", "村田沙耶香", "");
    place.book("books/d.epub", "Vanishing World", "Murata Sayaka", "");
    place.book("books/e.epub", "The Land in Winter", "Andrew Miller", "");
    place.book("books/f.epub", "Plumbing", "Andrew Miller", "");
    let mut library = place.library();
    let who = |l: &Library, name: &str| l.people().iter().find(|p| p.title() == name).cloned();
    let works = |l: &Library, name: &str| who(l, name).map_or(0, |p| p.person.as_ref().unwrap().works.len());
    let [en, ja, turned] = ["Sayaka Murata", "村田沙耶香", "Murata Sayaka"].map(|n| who(&library, n).unwrap());
    let alike: Vec<&str> = library.look_alikes(&en).iter().map(|p| p.title()).collect();
    assert_eq!(alike, ["Murata Sayaka"]);
    assert!(library.could_merge(&en, &ja) && !library.could_merge(&en, &library.items()[0]));

    library.set(ja.id, &id::RATING.into(), &["8".into()]).unwrap();
    let joined = library.merge_people(en.id, ja.id).unwrap();
    library.merge_people(turned.id, en.id).unwrap();
    let all = library.item(turned.id).unwrap();
    assert_eq!((works(&library, "Murata Sayaka"), all.value(id::RATING)), (4, &Value::Number(8.0)));
    assert_eq!(all.value(id::ALSO_KNOWN_AS).texts(), ["Sayaka Murata", "村田沙耶香"]);
    let konbini = lookup_id(&library, "Konbini");
    assert_eq!(library.person(konbini, "村田沙耶香").map(|p| p.id), Some(turned.id));
    // One of the names can go its own way again.
    let (key, _) = all.person.as_ref().unwrap().joined.iter().find(|(_, shown)| shown == "村田沙耶香").unwrap();
    library.separate(turned.id, &key.clone()).unwrap();
    assert_eq!((works(&library, "Murata Sayaka"), works(&library, "村田沙耶香")), (3, 1));
    library.undo(&joined).unwrap();

    // Two of one name, once someone says so.
    let miller = who(&library, "Andrew Miller").unwrap();
    let plumbing = lookup_id(&library, "Plumbing");
    let apart = library.set_apart(miller.id, plumbing).unwrap();
    let millers: Vec<ItemId> = library.people().iter().filter(|p| p.title() == "Andrew Miller").map(|p| p.id).collect();
    assert_eq!((millers.len(), works(&library, "Andrew Miller")), (2, 1));
    let other = library.person(plumbing, "Andrew Miller").unwrap().id;
    assert!(other != miller.id && millers.contains(&other));
    // And one again, either way.
    let merged = library.merge_people(miller.id, other).unwrap();
    assert_eq!(library.item(miller.id).unwrap().value(id::WORKS), &Value::Number(2.0));
    library.undo(&merged).unwrap();
    library.undo(&apart).unwrap();
    assert_eq!(works(&library, "Andrew Miller"), 2);
}

#[test]
fn tmdb_tells_two_of_one_name_apart_and_says_who_they_are() {
    let place = Place::new();
    fs::create_dir_all(place.path("books")).unwrap();
    for title in ["Heat (1995)", "Thief (1981)", "Dead Wood (2020)"] {
        fs::write(place.path(&format!("books/{title}.mkv")), title).unwrap();
    }
    let mut library = place.library();
    for (title, number) in [("Heat", 638), ("Thief", 638), ("Dead Wood", 9)] {
        let mut found = film(number * 10 + title.len() as u64, title, "Michael Mann");
        found.credits[0].person = number;
        found.credits[0].picture = Some(format!("/{number}.jpg"));
        library.choose(lookup_id(&library, title), &found).unwrap();
    }
    let manns: Vec<&Item> = library.people().iter().filter(|p| p.title() == "Michael Mann").collect();
    let mut works: Vec<usize> = manns.iter().map(|p| p.person.as_ref().unwrap().works.len()).collect();
    works.sort();
    assert_eq!(works, [1, 2]);
    let mann = library.person(lookup_id(&library, "Heat"), "Michael Mann").unwrap().clone();
    let person = mann.person.as_ref().unwrap();
    assert_eq!((person.portrait.as_deref(), &person.numbers[..]), (Some("/638.jpg"), &[(Service::Tmdb, 638)][..]));

    assert_eq!(library.person_due(mann.id).unwrap(), [(Service::Tmdb, 638)]);
    let details = PersonDetails {
        name: "Michael Mann".into(),
        also: vec!["마이클 만".into()],
        about: "An American director.".into(),
        born: Some("1943-02-05".into()),
        country: Some("United States of America".into()),
        ..PersonDetails::default()
    };
    library.keep_person(Service::Tmdb, 638, Some(&details)).unwrap();
    let mann = library.item(mann.id).unwrap();
    assert!(library.person_due(mann.id).unwrap().is_empty());
    assert_eq!(
        (mann.value(id::DESCRIPTION), mann.source(id::BORN)),
        (&text("An American director."), Some(Source::Online))
    );
    assert_eq!(mann.value(id::ALSO_KNOWN_AS).texts(), ["마이클 만"]);
}

/// Marks some words in an item's first file.
fn mark(library: &mut Library, item: ItemId, text: &str, at: f64) -> ItemId {
    let file = library.item(item).unwrap().files[0].id;
    let chapter = Some(format!("Part {}", (at * 10.0) as u32));
    let marked = Marked { text: text.into(), chapter, at, place: format!("{{{at}}}"), color: "Yellow".into() };
    library.highlight(file, marked).unwrap().0
}

fn marks(library: &Library) -> Vec<&str> {
    library.highlights().iter().map(Item::title).collect()
}

#[test]
fn highlights_are_items_that_come_from_their_book() {
    let place = Place::new();
    place.book("books/b.epub", "Solenoid", "Mircea Cărtărescu", "");
    place.book("books/a.epub", "Orbital", "Samantha Harvey", "");
    let mut library = place.library();
    let [orbital, solenoid] = [0, 1].map(|n| library.items()[n].id);
    let late = mark(&mut library, solenoid, "The last words.", 0.9);
    mark(&mut library, solenoid, "The first.\n\nAnd more.", 0.1);
    mark(&mut library, orbital, "Earth.", 0.5);
    assert_eq!(marks(&library), ["Earth.", "The first.\n\nAnd more.", "The last words."], "by book, then in order");
    assert_eq!(library.highlights_in(solenoid).count(), 2);
    assert_eq!(library.item(solenoid).unwrap().value(id::HIGHLIGHTS), &Value::Number(2.0));

    let found = library.item(late).unwrap();
    assert_eq!(found.highlight.as_ref().map(|h| (h.book, h.at, h.place.as_str())), Some((solenoid, 0.9, "{0.9}")));
    let shown = |l: &Library, p: &str| l.catalog().get(&p.into()).unwrap().kind.display(l.item(late).unwrap().value(p));
    for (property, value) in [
        (id::BOOK, "Solenoid"),
        (id::AUTHOR, "Mircea Cărtărescu"),
        (id::CHAPTER_TITLE, "Part 9"),
        (id::COLOR, "Yellow"),
        (id::TYPE, "Highlight"),
    ] {
        assert_eq!(shown(&library, property), value);
    }

    // They go by what the book is called now, and don't count as someone's works.
    library.set(solenoid, &id::TITLE.into(), &["A Solenoid".into()]).unwrap();
    library.set(solenoid, &id::AUTHOR.into(), &["M. Cărtărescu".into()]).unwrap();
    assert_eq!((shown(&library, id::BOOK), shown(&library, id::AUTHOR)), ("A Solenoid".into(), "M. Cărtărescu".into()));
    let author = library.people().iter().find(|p| p.title() == "M. Cărtărescu").unwrap();
    assert_eq!(author.value(id::WORKS), &Value::Number(1.0));

    // Only a view that asks for them has them.
    let count = |types: &[ItemType]| {
        evaluate(&View::new("V", types.to_vec()), library.catalog(), library.all(), "").order.len()
    };
    assert_eq!((count(&[]), count(&[ItemType::Highlight]), count(&[ItemType::Book])), (2, 3, 2));
    drop(library);
    let library = place.open();
    assert_eq!(library.highlights().len(), 3);
    assert_eq!(shown(&library, id::BOOK), "A Solenoid");
}

#[test]
fn a_highlight_has_a_note_a_color_and_whatever_else() {
    let place = Place::new();
    place.book("books/a.epub", "Orbital", "Samantha Harvey", "");
    let mut library = place.library();
    let book = library.items()[0].id;
    let one = mark(&mut library, book, "Earth.", 0.5);
    let two = mark(&mut library, book, "Sixteen sunrises.", 0.2);
    let set = |l: &mut Library, items: &[ItemId], property: &str, value: &str| {
        l.change(items, &property.into(), Change::Set(&[value.into()]))
    };
    set(&mut library, &[one], id::NOTE, "From above.\nAll of it.").unwrap();
    let recolored = set(&mut library, &[one, two], id::COLOR, "blue").unwrap();
    assert_eq!(recolored.items, 2);
    let color = |l: &Library, i: ItemId| l.item(i).unwrap().value(id::COLOR).clone();
    assert_eq!(color(&library, two), Value::Text("Blue".into()), "as it's named");
    assert!(set(&mut library, &[one], id::COLOR, "Urgent").unwrap_err().to_string().contains("Yellow, Green"));
    library.undo(&recolored).unwrap();
    assert_eq!(color(&library, one), Value::Text("Yellow".into()));
    let topic = library.define("Topic", Kind::List, &[]).unwrap();
    library.change(&[one], &topic, Change::Add("Space")).unwrap();

    // The book's author is the book's to change.
    let before = set(&mut library, &[one], id::AUTHOR, "Someone").unwrap();
    assert_eq!(before.items, 0);
    library.rename_value(&id::AUTHOR.into(), "Samantha Harvey", "S. Harvey").unwrap();
    assert!(library.item(one).unwrap().edited.iter().all(|p| p.as_str() != id::AUTHOR));
    assert_eq!(library.item(one).unwrap().value(id::AUTHOR).texts(), ["S. Harvey"]);

    let text = library.highlights_as_markdown(book);
    assert_eq!(
        text,
        "# Orbital\n\nS. Harvey\n\n## Part 2\n\n> Sixteen sunrises.\n\n## Part 5\n\n> Earth.\n\nFrom above.\nAll of it.\n"
    );
    let json = library.export().unwrap();
    assert_eq!(json["highlights"][1]["text"], "Earth.");
    assert_eq!(json["highlights"][1]["values"]["note"], "From above.\nAll of it.");
    assert_eq!(json["highlights"][1]["in"], json["items"][0]["id"]);
}

#[test]
fn removing_a_highlight_can_be_undone_with_all_it_had() {
    let place = Place::new();
    place.book("books/a.epub", "Orbital", "Samantha Harvey", "");
    let mut library = place.library();
    let book = library.items()[0].id;
    let one = mark(&mut library, book, "Earth.", 0.5);
    library.change(&[one], &id::NOTE.into(), Change::Set(&["From above.".into()])).unwrap();
    let before = library.remove_highlights(&[one, book]).unwrap();
    assert_eq!((before.items, library.highlights().len(), library.items().len()), (1, 0, 1), "only highlights go");
    assert!(library.items()[0].value(id::HIGHLIGHTS).is_none());
    library.undo(&before).unwrap();
    assert_eq!(library.item(one).unwrap().value(id::NOTE), &Value::Text("From above.".into()));

    // Taking back that it was made takes it away.
    let file = library.items()[0].files[0].id;
    let marked = Marked { text: "Again".into(), color: "Pink".into(), ..Marked::default() };
    let (id, before) = library.highlight(file, marked).unwrap();
    assert_eq!(library.item(id).unwrap().value(id::COLOR), &Value::Text("Pink".into()));
    library.undo(&before).unwrap();
    assert_eq!(marks(&library), ["Earth."]);
    assert!(library.highlight(file, Marked::default()).is_err(), "there has to be something");
}

#[test]
fn highlights_go_where_their_file_goes() {
    let place = Place::new();
    place.book("books/a.epub", "Orbital", "Samantha Harvey", "");
    place.book("books/b.epub", "Orbital: A Novel", "Harvey", "<dc:date>2023</dc:date>");
    let mut library = place.library();
    let [one, other] = [0, 1].map(|n| library.items()[n].id);
    mark(&mut library, one, "In one.", 0.5);
    mark(&mut library, other, "In the other.", 0.1);
    let merged = library.merge(one, other).unwrap();
    assert_eq!(library.highlights_in(one).map(Item::title).collect::<Vec<_>>(), ["In the other.", "In one."]);
    library.unmerge(&merged).unwrap();
    assert_eq!(library.highlights_in(other).map(Item::title).collect::<Vec<_>>(), ["In the other."]);

    // They're gone with the folder, and back with it.
    let root = library.roots()[0].id;
    library.remove_root(root).unwrap();
    assert!(library.highlights().is_empty() && library.items().is_empty());
    library.add_root(&place.path("books")).unwrap();
    assert_eq!(library.highlights().len(), 2);
}

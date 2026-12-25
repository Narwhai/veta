//! Drives veta-core from a terminal, for development until there's an app.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use clap::{Parser, Subcommand};
use veta_core::item::{Item, ItemId, Source};
use veta_core::online::{self, Answer, Film, MangaUpdates, Match, Online, OpenLibrary, Role, Tmdb, Work};
use veta_core::property::{ItemType, PropertyId, id};
use veta_core::query::{Direction, GroupBy, Sort, View, evaluate};
use veta_core::value::Value;
use veta_core::{Library, Result, scan};

#[derive(Parser)]
#[command(name = "veta-cli", version, about)]
struct Cli {
    /// Where the library is kept
    #[arg(long, env = "VETA_DATA")]
    data: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Add folders and scan them
    Add { folders: Vec<PathBuf> },
    /// Look for new, changed, moved and missing files
    Scan,
    /// List items
    List {
        /// Words to find in the title or the columns
        search: Vec<String>,
        /// A saved view to start from
        #[arg(long)]
        view: Option<String>,
        #[arg(long = "type", value_parser = item_type)]
        types: Vec<ItemType>,
        /// A property to sort by
        #[arg(long)]
        sort: Option<String>,
        #[arg(long)]
        desc: bool,
        /// A property to group by
        #[arg(long)]
        group: Option<String>,
        /// Properties to show after the title
        #[arg(long, value_delimiter = ',')]
        columns: Vec<String>,
    },
    /// Show everything about the items a search finds
    Show { search: Vec<String> },
    /// Set a property on an item; no values hides what its files say
    Set { item: String, property: String, values: Vec<String> },
    /// Go back to what an item's files say
    Reset { item: String, property: String },
    /// Look movies and shows up on TMDB, comics on MangaUpdates, and books on Open Library
    Match {
        /// Without one, films and shows are left out
        #[arg(long, env = "VETA_TMDB_KEY", hide_env_values = true)]
        key: Option<String>,
        /// Ask again about the ones that weren't matched
        #[arg(long)]
        again: bool,
    },
    /// Say how many items of each type have each property
    Coverage,
    /// List what looks like two copies of the same thing
    Copies,
}

fn item_type(s: &str) -> std::result::Result<ItemType, String> {
    let names = || ItemType::ALL.map(ItemType::code).join(", ");
    ItemType::from_code(&s.to_lowercase()).ok_or_else(|| format!("one of {}", names()))
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let data = cli.data.or_else(|| Some(dirs::data_dir()?.join("veta"))).ok_or("No data folder; use --data")?;
    let (mut library, warnings) = Library::open(&data)?;
    warnings.iter().for_each(|w| eprintln!("{w}"));
    // Output cut short by `head` isn't an error.
    let mut out = std::io::stdout().lock();
    match run(&mut library, cli.command, &mut out) {
        Err(e) if e.downcast_ref::<std::io::Error>().is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) => {
            Ok(())
        }
        result => result,
    }
}

fn run(library: &mut Library, command: Command, out: &mut impl Write) -> Result<()> {
    match command {
        Command::Add { folders } => {
            for folder in folders {
                library.add_root(&folder)?;
            }
            rescan(library, out)
        }
        Command::Scan => rescan(library, out),
        Command::List { search, view, types, sort, desc, group, columns } => {
            let mut view = match view {
                Some(name) => {
                    library.views().iter().find(|v| v.name.eq_ignore_ascii_case(&name)).ok_or("No such view")?.clone()
                }
                None => View::new("list", types),
            };
            let direction = if desc { Direction::Desc } else { Direction::Asc };
            if let Some(name) = sort {
                view.sorts = vec![Sort { property: property(library, &name)?, direction }];
            }
            if let Some(name) = group {
                view.group_by = Some(GroupBy { property: property(library, &name)?, direction: Direction::Asc });
            }
            if !columns.is_empty() {
                view.columns = columns.iter().map(|c| property(library, c)).collect::<Result<_>>()?;
            }
            list(library, &view, &search.join(" "), out)
        }
        Command::Show { search } => {
            let words: Vec<String> = search.iter().map(|w| w.to_lowercase()).collect();
            for item in library.items().iter().filter(|i| i.matches(library.catalog(), &[], &words)) {
                show(library, item, out)?;
            }
            Ok(())
        }
        Command::Set { item, property: name, values } => {
            let (item, property) = (find(library, &item)?, property(library, &name)?);
            library.set(item, &property, &values)?;
            show(library, library.item(item).ok_or("The item is gone")?, out)
        }
        Command::Reset { item, property: name } => {
            let (item, property) = (find(library, &item)?, property(library, &name)?);
            library.reset(item, &property)?;
            show(library, library.item(item).ok_or("The item is gone")?, out)
        }
        Command::Match { key, again } => look_up(library, key.as_deref(), again, out),
        Command::Coverage => coverage(library, out),
        Command::Copies => {
            for item in library.items() {
                for other in library.look_alikes(item).into_iter().filter(|o| o.id > item.id) {
                    let kinds = (item.item_type.label(), other.item_type.label());
                    writeln!(out, "{}  [{}]  =  {}  [{}]", item.title(), kinds.0, other.title(), kinds.1)?;
                }
            }
            Ok(())
        }
    }
}

fn property(library: &Library, name: &str) -> Result<PropertyId> {
    let property = library.catalog().find(name).ok_or_else(|| format!("No property called “{name}”"))?;
    Ok(property.id.clone())
}

/// An item by id, or by words only its title has.
fn find(library: &Library, search: &str) -> Result<ItemId> {
    if let Some(id) = ItemId::parse(search) {
        return Ok(id);
    }
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    let mut found = library.items().iter().filter(|i| i.matches(library.catalog(), &[], &words));
    match (found.next(), found.next()) {
        (Some(item), None) => Ok(item.id),
        (None, _) => Err(format!("Nothing matches “{search}”").into()),
        (Some(a), Some(b)) => Err(format!("“{}” and “{}” both match; use the id", a.title(), b.title()).into()),
    }
}

fn rescan(library: &mut Library, out: &mut impl Write) -> Result<()> {
    let start = std::time::Instant::now();
    let found = scan::scan(&library.known()?, |stage, done, total| {
        if done == total || done % 50 == 0 {
            eprint!("\r{stage:?} {done}/{total}   ");
        }
        true
    });
    eprintln!();
    let report = library.apply(found.ok_or("Stopped")?)?;
    report.problems.iter().try_for_each(|p| writeln!(out, "! {p}"))?;
    writeln!(
        out,
        "{} added, {} copies, {} moved, {} changed, {} missing; {} items in all ({:.1} s)",
        report.added,
        report.copies,
        report.moved,
        report.changed,
        report.missing,
        library.items().len(),
        start.elapsed().as_secs_f64()
    )?;
    Ok(())
}

fn look_up(library: &mut Library, key: Option<&str>, again: bool, out: &mut impl Write) -> Result<()> {
    if again {
        let unmatched = |i: &&Item| matches!(i.matched, Match::NotFound | Match::Unsure(_));
        let items: Vec<ItemId> = library.items().iter().filter(unmatched).map(|i| i.id).collect();
        items.into_iter().try_for_each(|i| library.forget_match(i))?;
    }
    let start = std::time::Instant::now();
    let answers = Mutex::new(Vec::new());
    let online =
        Online { tmdb: key.map(Tmdb::new), manga: Some(MangaUpdates::default()), books: Some(OpenLibrary::default()) };
    let due: Vec<_> = library.due()?.into_iter().filter(|l| online.knows(l.kind)).collect();
    let total = due.len();
    let ended = online::look_up_all(&online, due, |lookup, answer| {
        let mut answers = answers.lock().unwrap_or_else(|e| e.into_inner());
        answers.push((lookup, answer));
        eprint!("\r{}/{total}   ", answers.len());
        true
    });
    eprintln!();
    let answers = answers.into_inner().unwrap_or_else(|e| e.into_inner());
    library.answer(&answers)?;
    let named = |f: &Film| {
        let maker = if matches!(f.work, Work::Comic | Work::Book) { Role::Author } else { Role::Director };
        let director: Vec<&str> = f.people(maker).collect();
        let year = f.year().map(|y| y.to_string()).unwrap_or_default();
        let size = f.minutes.map(|m| format!("{m} min")).or_else(|| Some(format!("{} parts", f.total()?)));
        format!("{} ({year}, {}, {})", f.title, director.join(" & "), size.unwrap_or_default())
    };
    let (mut sure, mut unsure, mut nothing) = (Vec::new(), Vec::new(), Vec::new());
    for (lookup, answer) in &answers {
        let year = lookup.year.map(|y| y.to_string()).unwrap_or_default();
        let lengths = lookup.lengths.iter().map(|l| format!("{l:.0}")).collect::<Vec<_>>().join("/");
        let asked = format!("{} [{year}, {lengths} min]", lookup.title);
        match answer {
            Answer::Sure(film) => sure.push(format!("{asked}  →  {}", named(film))),
            Answer::Unsure(films) => {
                unsure.push(format!("{asked}  ?  {}", films.iter().map(named).collect::<Vec<_>>().join("  |  ")))
            }
            Answer::Nothing => nothing.push(asked),
        }
    }
    for (title, lines) in [("Matched", &mut sure), ("To check", &mut unsure), ("Not found", &mut nothing)] {
        lines.sort();
        writeln!(out, "\n{title} ({})", lines.len())?;
        lines.iter().try_for_each(|l| writeln!(out, "  {l}"))?;
    }
    writeln!(out, "\n{:.1} s", start.elapsed().as_secs_f64())?;
    Ok(ended?)
}

fn list(library: &Library, view: &View, search: &str, out: &mut impl Write) -> Result<()> {
    let catalog = library.catalog();
    let row = |out: &mut dyn Write, i: usize| -> Result<()> {
        let item = &library.items()[i];
        let cells: Vec<String> = view
            .columns
            .iter()
            .filter_map(|c| Some(catalog.get(c)?.kind.display(item.value(c.as_str()))))
            .map(|c| if c.is_empty() { "–".into() } else { c })
            .collect();
        let gone = if library.is_available(item) { "" } else { "  (missing)" };
        Ok(writeln!(out, "{}  ·  {}{gone}", item.title(), cells.join("  ·  "))?)
    };
    let result = evaluate(view, catalog, library.items(), search);
    for section in &result.sections {
        writeln!(out, "\n{} ({})", section.title, section.items.len())?;
        section.items.iter().try_for_each(|&i| row(out, i))?;
    }
    if result.sections.is_empty() {
        result.order.iter().try_for_each(|&i| row(out, i))?;
    }
    writeln!(out, "\n{} items", result.order.len())?;
    Ok(())
}

fn show(library: &Library, item: &Item, out: &mut impl Write) -> Result<()> {
    writeln!(out, "{}  [{}]  {}", item.title(), item.item_type.label(), item.id)?;
    for property in library.catalog().iter().filter(|p| p.id.as_str() != id::TITLE) {
        let value = item.value(property.id.as_str());
        let from = match item.source(property.id.as_str()) {
            Some(Source::Edit) => "  (edited)",
            Some(Source::Name) => "  (from its name)",
            Some(Source::Online) => "  (online)",
            _ => "",
        };
        if !value.is_none() || from == "  (edited)" {
            writeln!(out, "  {}: {}{from}", property.name, property.kind.display(value))?;
        }
    }
    for file in &item.files {
        let gone = if file.missing_since.is_some() { "  (missing)" } else { "" };
        writeln!(out, "  {}{gone}", file.path.display())?;
    }
    writeln!(out)?;
    Ok(())
}

fn coverage(library: &Library, out: &mut impl Write) -> Result<()> {
    for t in ItemType::ALL {
        let items: Vec<&Item> = library.items().iter().filter(|i| i.item_type == t).collect();
        if items.is_empty() {
            continue;
        }
        writeln!(out, "{} ({})", t.label(), items.len())?;
        for property in library.catalog().iter().filter(|p| p.applies_to(t)) {
            let have = |source: Source| {
                let has = |i: &&&Item| {
                    i.source(property.id.as_str()) == Some(source) && *i.value(property.id.as_str()) != Value::None
                };
                items.iter().filter(has).count()
            };
            let (edited, file, name, computed) =
                (have(Source::Edit), have(Source::File), have(Source::Name), have(Source::Computed));
            let total = edited + file + name + computed;
            if total > 0 && computed == 0 {
                writeln!(out, "  {:<20} {total:>4}   file {file}, name {name}, edited {edited}", property.name)?;
            }
        }
    }
    Ok(())
}

//! Matching movies with films on TMDB: the offer to do it, choosing between films, the page of
//! ones to check, and its settings.

use std::sync::Arc;

use rune::ScrollSpec;
use veta_core::online::{self, Film, Match, Role, Size, Titles};

use super::*;
use crate::app::films::{KEY_PAGE, has_built_in_key};
use crate::art::Subject;

const POSTER_W: f32 = 104.0;

/// The offer, above what a view lists, until someone takes it or not.
pub fn offer(s: &App, p: &Palette) -> Option<El> {
    if !s.offers_films() {
        return None;
    }
    let words = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(text("Get posters, casts and more for your films and shows?").font(TITLE).color(p.tx))
        .child(
            text("Veta can look them up on TMDB, a free film and TV database. That sends TMDB their titles, directors and years.")
                .font(SMALL)
                .color(p.tx2)
                .wrap(),
        );
    let bar = row()
        .key("films-offer")
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(8.0)
        .radius(6.0)
        .center_y()
        .fill(p.ui.alpha(0.28))
        .child(icon(&icons::MOVIE, 18.0).color(p.accent))
        .child(el().w(2.0))
        .child(words)
        .child(quiet("films-later", "No thanks", p).on_press(|s: &mut App| s.turn_films(false)))
        .child(
            button("films-accept", &icons::SEARCH, "Look them up", true, p)
                .on_press(|s: &mut App, tx: &mut Tx| s.accept_films(tx)),
        );
    Some(el().w_full().px(20.0).pb(12.0).child(bar))
}

/// A button that's only its words.
fn quiet(key: impl Into<String>, label: &str, p: &Palette) -> El {
    text(label.to_owned())
        .key(key.into())
        .font(TITLE)
        .color(p.tx2)
        .px(9.0)
        .py(6.0)
        .radius(5.0)
        .hover(p.ui.alpha(0.5))
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
}

/// What an item's page offers for its film, beside Watch and Show in folder.
pub fn actions(s: &App, item: &Item, p: &Palette) -> Vec<El> {
    if !item.item_type.is_on_tmdb() {
        return Vec::new();
    }
    let is_show = item.item_type == ItemType::Show;
    let id = item.id;
    let mut out = Vec::new();
    if let Some(film) = item.film() {
        let url = film.url();
        out.push(button("film-page", &icons::LINK, "TMDB", false, p).help("Its page on TMDB").on_press(
            move |s: &mut App, tx: &mut Tx| {
                if let Err(e) = tx.open_url(&url) {
                    s.say(format!("Couldn't open TMDB: {e:?}"));
                }
            },
        ));
    }
    let is_open = s.films.finder.as_ref().is_some_and(|f| f.item == id);
    if s.can_look_up() && !is_open && !matches!(item.matched, Match::Unsure(_)) {
        let label = match (item.film().is_some(), is_show) {
            (true, false) => "Wrong film?",
            (true, true) => "Wrong show?",
            (false, false) => "Find film…",
            (false, true) => "Find show…",
        };
        out.push(
            button("film-find", &icons::SEARCH, label, false, p)
                .on_press(move |s: &mut App, tx: &mut Tx| s.start_finding(id, tx)),
        );
    }
    out
}

/// Films to choose from for an item, when it could be several or someone's searching.
pub fn chooser(s: &App, item: &Item, p: &Palette, kit: &Kit) -> Option<El> {
    let id = item.id;
    let finder = s.films.finder.as_ref().filter(|f| f.item == id);
    if finder.is_none() && !matches!(item.matched, Match::Unsure(_)) {
        return None;
    }
    let films = s.candidates(item);
    let cards = films.iter().map(|film| candidate(s, id, film, p));
    let said = match finder {
        Some(f) if f.is_searching() => Some("Searching…".to_owned()),
        Some(f) if f.error.is_some() => f.error.clone(),
        Some(f) if f.films.as_ref().is_some_and(Vec::is_empty) => {
            Some("TMDB has nothing by that name. Try its original title, or paste a link to its TMDB page.".to_owned())
        }
        _ => None,
    };
    let top = match finder {
        Some(f) => {
            let field = TextInput::new(&f.input)
                .label("Film")
                .placeholder("Title, title and year, or a TMDB or IMDb link")
                .leading_icon(&rune_kit::glyphs::SEARCH)
                .width(None)
                .on_edit(|s: &mut App| s.finder_input())
                .on_submit(|s: &mut App, _| s.find_films())
                .on_key(|s: &mut App, ev, _| {
                    let is_escape = ev.key == rune::Key::Escape;
                    if is_escape {
                        s.films.finder = None;
                    }
                    is_escape
                })
                .build(kit)
                .key("film-search")
                .grow(1.0)
                .shrink()
                .min_w(0.0);
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(field)
                .child(quiet("film-search-go", "Search", p).on_press(|s: &mut App| s.find_films()))
                .child(quiet("film-search-close", "Cancel", p).on_press(|s: &mut App| s.films.finder = None))
        }
        None => {
            let asked = match (films.len(), item.item_type) {
                (1, _) => "Is it this one?",
                (_, ItemType::Show) => "Which show is this?",
                _ => "Which film is this?",
            };
            row().w_full().child(text(asked).font(GROUP).color(p.tx))
        }
    };
    let mut bottom = row().gap(4.0).flex_wrap();
    if finder.is_none() && s.can_look_up() {
        bottom = bottom.child(
            quiet(format!("film-search-{id}"), "Search…", p)
                .on_press(move |s: &mut App, tx: &mut Tx| s.start_finding(id, tx)),
        );
    }
    if item.matched != Match::Refused {
        let label = match films.len() {
            _ if item.film().is_some() => "Not on TMDB",
            1 => "No",
            _ => "None of these",
        };
        bottom = bottom.child(
            quiet(format!("film-none-{id}"), label, p)
                .help("Leaves it as its file says, and doesn't look it up again")
                .on_press(move |s: &mut App| s.refuse_films(id)),
        );
    }
    let is_decided = matches!(item.matched, Match::Refused | Match::Film { chosen: true, .. });
    if finder.is_some() && s.can_look_up() && is_decided {
        bottom = bottom.child(
            quiet(format!("film-again-{id}"), "Let Veta choose", p).on_press(move |s: &mut App| s.look_up_again(id)),
        );
    }
    Some(
        col()
            .key(format!("chooser-{id}"))
            .w_full()
            .padding(12.0)
            .gap(10.0)
            .radius(6.0)
            .fill(p.ui.alpha(0.2))
            .child(top)
            .children(said.map(|said| text(said).key("film-search-said").font(BODY).color(p.tx2).wrap()))
            .children((!films.is_empty()).then(|| row().w_full().gap(14.0).flex_wrap().items_start().children(cards)))
            .child(bottom),
    )
}

/// What tells films apart: "1985 · Edward Yang · 1:59:00".
fn told_apart(film: &Film) -> Vec<String> {
    let director = film.people(Role::Director).collect::<Vec<_>>().join(", ");
    let year = film.year().map(|y| y.to_string()).unwrap_or_default();
    let length = film.minutes.map(minutes).unwrap_or_default();
    let when = [year, length].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
    [director, when].into_iter().filter(|s| !s.is_empty()).collect()
}

fn minutes(total: u32) -> String {
    if total < 60 { format!("{total} min") } else { format!("{} h {} min", total / 60, total % 60) }
}

fn candidate(s: &App, item: veta_core::item::ItemId, film: &Arc<Film>, p: &Palette) -> El {
    let chosen = film.clone();
    let subject = film.poster.as_deref().map(|path| Subject::Film(path, Size::Small));
    let image = subject.and_then(|subject| s.art.as_ref()?.first(&[subject]));
    let poster = el().w_full().aspect_ratio(2.0 / 3.0).radius(4.0).fill(p.ui.alpha(0.45));
    let poster = match image {
        Some(image) => poster.pixels_fit(image.pixels(), SurfaceFit::Fill),
        None => poster.center().child(icon(&icons::MOVIE, 24.0).color(p.tx3)),
    };
    let under = told_apart(film);
    let also = (film.original_title != film.title).then(|| film.original_title.clone());
    col()
        .key(format!("film-{item}-{}", film.id))
        .w(POSTER_W)
        .gap(2.0)
        .cursor(Cursor::Pointer)
        .role("button")
        .focusable(true)
        .label(format!("{}, {}", film.title, under.join(", ")))
        .help("This one")
        .on_press(move |s: &mut App| s.choose_film(item, &chosen))
        .child(poster.hover(Color::WHITE.alpha(0.1)))
        .child(el().h(4.0))
        .child(text(film.title.clone()).font(TITLE).color(p.tx).max_lines(2))
        .children(also.map(|t| text(t).font(SMALL).color(p.tx2).max_lines(1)))
        .children(under.into_iter().map(|line| text(line).font(SMALL).color(p.tx3).max_lines(2)))
}

/// Every film that could be one of several, to go through in one sitting.
pub fn matches_page(s: &App, p: &Palette, kit: &Kit) -> El {
    let items: Vec<&Item> = s.to_check().collect();
    let about = match items.len() {
        0 => "Nothing left to check.",
        _ => {
            "These could be one of several, or didn't quite agree with the one that was found. Press the right one's poster."
        }
    };
    let sections = items.into_iter().map(|item| {
        let id = item.id;
        let file = item.main_file().and_then(|f| f.path.file_name()).map(|n| n.to_string_lossy().into_owned());
        let length = shown(Kind::Duration, item.value(id::DURATION));
        let known = [Some(byline(item)).filter(|b| !b.is_empty()), length].into_iter().flatten();
        let title = row()
            .gap(10.0)
            .items_baseline()
            .child(
                text(item.title().to_owned())
                    .key(format!("check-title-{id}"))
                    .font(HEADING)
                    .color(p.tx)
                    .cursor(Cursor::Pointer)
                    .role("link")
                    .on_press(move |s: &mut App| s.show_item(id))
                    .truncate()
                    .shrink(),
            )
            .child(text(known.collect::<Vec<_>>().join("  ·  ")).font(BODY).color(p.tx2).truncate());
        col()
            .key(format!("check-{id}"))
            .w_full()
            .gap(6.0)
            .child(title)
            .children(file.map(|f| text(f).font(SMALL).color(p.tx3).truncate()))
            .children(chooser(s, item, p, kit))
    });
    let body = col()
        .key("matches-body")
        .w_full()
        .max_w(1000.0)
        .px(28.0)
        .pt(10.0)
        .pb(40.0)
        .gap(26.0)
        .child(
            col()
                .gap(10.0)
                .child(back_button(s, p))
                .child(text(sentence(&format!("{} to check", s.to_check_word()))).font(PAGE_TITLE).color(p.tx))
                .child(text(about).key("matches-about").font(BODY).color(p.tx3).wrap()),
        )
        .children(sections);
    col().key("matches-page").w_full().h_full().scroll(ScrollSpec { stick_bottom: false }).child(body)
}

fn sentence(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// What looking films up is doing, or needs, in the header.
pub fn status(s: &App, p: &Palette) -> Option<El> {
    if let Some(run) = &s.films.run {
        return Some(super::header::progress("films-status", "Looking things up", run.done, run.total, p));
    }
    if let Some(trouble) = &s.films.trouble {
        let said = match trouble {
            online::Trouble::Key(_) => "TMDB needs a key",
            online::Trouble::Away(_) => "Couldn't reach TMDB",
        };
        return Some(
            menu_row("films-trouble", &icons::ALERT, said, p)
                .help(trouble.to_string())
                .on_press(|s: &mut App| s.show_settings()),
        );
    }
    let count = s.to_check().count();
    let on = s.page == Page::Matches;
    (count > 0).then(|| {
        let word = s.to_check_word();
        let said = if count == 1 {
            format!("1 {} to check", word.trim_end_matches('s'))
        } else {
            format!("{count} {word} to check")
        };
        menu_row("films-check", &icons::MOVIE, &said, p)
            .fill(p.ui.alpha(if on { 0.55 } else { 0.0 }))
            .on_press(|s: &mut App| s.show_matches())
    })
}

pub fn settings(s: &App, p: &Palette, kit: &Kit) -> El {
    let current = if s.prefs.films == Some(true) { "on" } else { "off" };
    let switch = segments("films", &[("on", "On", None), ("off", "Off", None)], current, p, |s: &mut App, v| {
        s.turn_films(v == "on")
    });
    let row_of =
        |label: &str| row().w_full().gap(12.0).center_y().child(text(label.to_owned()).font(BODY).color(p.tx2).w(70.0));
    let field = TextInput::new(&s.films.key)
        .label("TMDB key")
        .placeholder(if has_built_in_key() {
            "Optional: a key of your own"
        } else {
            "Paste an API key or access token"
        })
        .width(None)
        .on_edit(|s: &mut App| &mut s.films.key)
        .on_submit(|s: &mut App, _| s.save_key())
        .on_focus_change(|s: &mut App, focused, _| {
            if !focused {
                s.save_key();
            }
        })
        .build(kit)
        .key("tmdb-key")
        .grow(1.0)
        .shrink()
        .min_w(0.0);
    let get = button("tmdb-get-key", &icons::LINK, "Get a key", false, p).on_press(|s: &mut App, tx: &mut Tx| {
        if let Err(e) = tx.open_url(KEY_PAGE) {
            s.say(format!("Couldn't open {KEY_PAGE}: {e:?}"));
        }
    });
    let about_key = match has_built_in_key() {
        true => "Veta comes with a key. Add your own if you'd rather not share it with everyone else who uses Veta.",
        false => {
            "This build has no key, so it needs yours. They're free: make a TMDB account, ask for a key there, and paste it here."
        }
    };
    let [matched, to_check, missing] = s.film_counts();
    let mut state = row().w_full().gap(8.0).center_y().min_h(30.0);
    if let Some(trouble) = &s.films.trouble {
        state = state
            .child(text(trouble.to_string()).key("films-error").role("alert").font(BODY).color(p.red).wrap().shrink())
            .child(button("films-retry", &icons::RESCAN, "Try again", false, p).on_press(|s: &mut App| s.look_up()));
    } else if let Some(run) = &s.films.run {
        state = state.child(text(format!("Looking up {} of {}…", run.done, run.total)).font(BODY).color(p.tx2));
    } else if matched + to_check + missing > 0 {
        let said = format!("{matched} matched  ·  {to_check} to check  ·  {missing} not found");
        state = state.child(text(said).font(BODY).color(p.tx2));
        if to_check > 0 {
            state = state.child(
                button("films-to-check", &icons::MOVIE, "Check them", false, p)
                    .on_press(|s: &mut App| s.show_matches()),
            );
        }
    }
    let credit = row()
        .gap(12.0)
        .center_y()
        .pt(4.0)
        .child(el().size(92.0, 12.0).center().child(icon(&icons::TMDB_LOGO, 92.0)))
        .child(text(online::NOTICE).font(SMALL).color(p.tx3).wrap().shrink());
    let about = "Veta can look your films and shows up on TMDB for posters, directors, casts and more. That sends TMDB their titles, directors, years and IMDb IDs, and nothing else. What you typed yourself always stays.";
    let label = |t: Titles| match t {
        Titles::English => "English",
        Titles::Latin => "Original, if in Latin letters",
        Titles::Original => "Original",
    };
    let titles = segments(
        "titles",
        &Titles::ALL.map(|t| (t.id(), label(t), None)),
        s.prefs.titles.id(),
        p,
        |s: &mut App, id| {
            if let Some(titles) = Titles::ALL.into_iter().find(|t| t.id() == id) {
                s.set_titles(titles);
            }
        },
    );
    let shown = match s.prefs.titles {
        Titles::English => "Friday Night, Yi Yi",
        Titles::Latin => "Vendredi soir, Yi Yi",
        Titles::Original => "Vendredi soir, 一一",
    };
    let about_titles = format!("Such as {shown}. Search finds a film by either title.");
    super::settings::section("settings-films", "Film details", about, p)
        .child(row_of("Look up").child(switch))
        .child(row_of("Titles").child(titles))
        .child(hint(&about_titles, p))
        .child(row_of("Key").child(field).child(get))
        .child(hint(about_key, p))
        .child(state)
        .child(credit)
}

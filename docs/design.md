# Design

## What it's for

One library for everything on disk, with views and properties people shape themselves. It only
indexes files: they stay where they are and are never changed. Opening one uses the default app
until Veta has a reader for that type that people would choose anyway.

## Items and files

An **item** is a book or a movie. A **file** is one copy of it. Peri names an album by its tags,
which works because music is tagged well. Here most PDFs have no title, and one book often exists as
several files that differ, so an item has a permanent id of its own (a UUID, so libraries can be
merged one day) and files belong to it.

A scan keeps a file's item when the file is changed, moved or renamed. Moves are found by a
fingerprint: a hash of the size with the start, middle and end. A new file joins an existing item if
it has the same content, the same ISBN, IMDb or TMDB ID, or the same title together with the same
author (books) or year (movies). Similar titles are never guessed at. `merge` and `split` correct it.

Nothing is deleted by a scan. A file that's gone is marked missing, one on an unplugged drive isn't
even that, and removing a folder only hides its items.

## Where a value comes from

Each source is kept apart, and the first that has a value wins:

1. what someone typed (`edits`), even when that's nothing
2. what the file says
3. what its name says

Online sources will go between 1 and 2. So a rescan never overwrites an edit, and undoing an edit
brings back what was there.

A movie's title tag is skipped when its name gives a year. Names like `Title (Director, 1971)` are
written by people; title tags are mostly left by the program that made the file.

Values are stored as text, a JSON list per property whatever its kind, and read into numbers and
dates when loaded. A date is as precise as its source: a year, a month or a day.

## Storage

- `library.db` (SQLite) is the source of truth: folders, items, files, edits, properties and views.
  File paths are relative to their folder, so moving a library is moving its folders.
- `cache.db` holds what reading each file gave, by fingerprint, and its cover or still. Deleting it
  only costs the time to make them again.
- `backups/` has a copy of `library.db` for each of the last seven days it was opened, one from
  before each upgrade of its tables, and `library.json`, which anything can read.

Everything is loaded into memory and queried there, as in Peri. Don't open the live database from a
synced or network folder: SQLite can't lock it reliably there.

Veta's own properties are in the code and people's are rows, but both are found by id and used
alike. Renaming a value also rewrites the views that name it, in the same transaction, which is why
views are in the database and values need no ids of their own.

## The app

It holds a `Library` and draws from it. Scans and pictures run on threads that hand back results the
window takes when it's woken, so nothing waits for a disk. A view being changed is shown at once and
saved half a second after the last change.

Books show their cover. Films have none until online matching brings posters, so they show a frame
from a fifth of the way in, and a view without books has wide cards for them. A view with both
crops everything to a book's shape.

## Not built yet

In the order planned:

1. Editing several items at once, renaming a value everywhere (the core does it already), changing
   a property's kind, and merging two items by hand.
2. Calibre import. Online matching: TMDB (attribution, a 6-month limit on caching, nothing AI may
   use) and Open Library (3 requests a second when the app says who it is).
3. People as records, so one person can be an author, a director and a composer.
4. The EPUB reader, below. Then comics, PDF and video.

Status and progress are properties already, set by hand until a reader fills them in. Reading
positions will belong to the file, since copies differ, and be stored with the text around them so
they survive a changed file. Highlights get their own table, so views can list them.

## The EPUB reader

Rune has no HTML or CSS engine, and can't host a webview on Linux. GPUI is no better off. So pages
come from a fork of Chapbook (`~/Repos/chapbook`, github.com/Narwhai/chapbook, MIT or Apache-2.0),
which lays them out and hands over an image or drawing instructions.

It was tried on 76 books against Chrome in December 2026: none crashed, a book opened in about 85 ms
and a page turned in 4. Two bugs found are fixed in the fork, on its `veta` bookmark: self-closing
tags swallowing a chapter, and only the first face of a font family loading. Still to fix there, with
how many of the 76 books have it:

- superscripts are flattened, so N² reads "N2" (23)
- drop caps are wrong or missing (about 18)
- small caps are ignored (17)
- narrow table columns break words, and symbols in some equations are garbled
- images chosen by a media query, such as some chapter headings, don't show
- fonts named by a book but not installed fall back to sans-serif; choose the default faces ourselves

MuPDF is the fallback: it lost no text, but is AGPL and has weaker layout. Rune's own paragraph
justification (`rune-justify`) could replace Chapbook's once the gaps are closed.

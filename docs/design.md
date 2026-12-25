# Design

## What it's for

One library for everything on disk, with views and properties people shape themselves. It only
indexes files: they stay where they are and are never changed. Opening one uses the default app
until Veta has a reader for that type that people would choose anyway.

## Items and files

An **item** is a book, a document, a movie, a show, an episode, a comic or a volume of one. A **file** is one copy
of it. Peri names an album by its tags,
which works because music is tagged well. Here most PDFs have no title, and one book often exists as
several files that differ, so an item has a permanent id of its own (a UUID, so libraries can be
merged one day) and files belong to it.

A scan keeps a file's item when the file is changed, moved or renamed. Moves are found by a
fingerprint: a hash of the size with the start, middle and end. A new file joins an existing item if
it has the same content, the same ISBN, IMDb or TMDB ID, or the same title together with the same
author (books) or year (movies). Similar titles are never guessed at. `merge` and `split` correct it.

Merging is by hand, and the app offers what `look_alikes` finds: matched with the same work, or with
the same title before its subtitle and no author, director or year that disagrees. It can only
offer, since a translation is the same work and someone may well want both. `merge` hands back what
`unmerge` needs to undo it.

Nothing is deleted by a scan. A file that's gone is marked missing, one on an unplugged drive isn't
even that, and removing a folder only hides its items.

## Series

A show or a comic is an item too. It has episodes or volumes (`parent` in the database) where others
have files, so it can have a status, a rating, a match and people's own properties like any other.
`Library::gather` puts new parts in their series by the name their files give it, and makes the
series when there's none. Renaming a series keeps that working, because its parts remember what their
files call it. Giving a part another *Series* moves it.

A view lists series as one, and what's in them only when it asks for episodes or volumes by type. So
does Home. Book series aren't items: a novel stands on its own, and a series is only a property.

What a series says comes from its parts where nothing better does: its title, year, authors, length
and size, and its status. It's in progress once a part is, and finished when all of them are. What's
next is the first unfinished part after the last finished one.

Comics are CBZ files, with the first page as the cover. Volumes, issues and chapters are all called
volumes here; chapters are numbered apart, and come after volumes. A comic without a number is one
whole item with its file. CBR isn't read yet; libarchive could.

## PDFs

`extract/pdf.rs` reads them with hayro, which is pure Rust, under a permissive licence, and draws
pages too, so a reader can be built on it. On 276 PDFs in December 2026 it failed on one, which was
empty, and opening, reading ten pages and drawing the cover took about 15 ms. It gets files nobody
checked, so it runs on a thread that may panic or take too long.

A PDF with an ISBN or 60 pages is a book, and anything else a document. A book in EPUB and PDF is one
item. What a PDF says about itself is often left over from the program or the person that made it, so
only what reads like a title or a full name is taken, and its file's name fills the gaps. The ISBN and
the year come from the copyright page. A year without an ISBN beside it isn't trusted: it can be a
picture's.

## Where a value comes from

Each source is kept apart, and the first that has a value wins:

1. what someone typed (`edits`), even when that's nothing
2. the film it was matched with
3. what the file says
4. what its name says
5. the parts of a series, or the series of a part

So a rescan or a new match never overwrites an edit, and undoing an edit
brings back what was there.

A movie's title tag is skipped when its name gives a year. Names like `Title (Director, 1971)` are
written by people; title tags are mostly left by the program that made the file.

Values are stored as text, a JSON list per property whatever its kind, and read into numbers and
dates when loaded. A date is as precise as its source: a year, a month or a day.

## Storage

- `library.db` (SQLite) is the source of truth: folders, items, files, edits, properties, views,
  matches, openings, places and highlights.
  File paths are relative to their folder, so moving a library is moving its folders.
- `cache.db` holds what reading each file gave, by fingerprint, its cover or still, and what TMDB
  said about films, with their posters. Deleting it only costs the time to get them again.
- `backups/` has a copy of `library.db` for each of the last seven days it was opened, one from
  before each upgrade of its tables, and `library.json`, which anything can read.

Everything is loaded into memory and queried there, as in Peri. Don't open the live database from a
synced or network folder: SQLite can't lock it reliably there.

Veta's own properties are in the code and people's are rows, but both are found by id and used
alike. Renaming a value also rewrites the views that name it, in the same transaction, which is why
views are in the database and values need no ids of their own.

## Music and audiobooks

An album is one item and its songs are its files, not items of their own: 1,600 songs would bury
everything else. So Veta knows an album's songs only from their files. `File::track` says which each is, and `Item::tracks` lists them once each, however many copies
there are.

A song's tags say which album it's on, and the album's title, artist and year put it there. That's
Peri's rule too, and both find the same 196 albums in the same 1,662 files. What an album says is what
its songs say together: every genre and guest of any of them, the first date there is, and all of
their lengths. A file that names no album goes by its folder if its name starts with a number, and
is an *Audio* by itself otherwise.

An audiobook is the same thing with an author for an artist. It's matched with Open Library, as books
are.

### Playing them

Veta plays whole things: an album from start to finish, a book from where it was left. What's about
songs stays in Peri: views of songs, everyone credited on one, labels, bands and their members, play
counts and Last.fm. *Open in Peri* leads there. Whether Veta should do all of that one day is for
much later, once it's been lived with.

- `player/queue.rs` is Peri's queue. It holds files by id, so it survives a scan, and `queue.json`
  beside the library brings it back. Peri asks before an album replaces songs that were queued by
  hand; here it just does, and the message can undo it.
- `player/audio.rs` is rodio. The next song is given to the player five seconds before it's needed and
  waits behind the one that plays, so there's no gap. It can't be taken back, so if the queue changes
  in those seconds the one that plays is loaded again where it is.
- A new player starts with a short silence that swallows up to 512 samples of what follows. So a song
  goes in before the player is connected to anything.
- What rodio can't decode (Opus, Monkey's Audio, WavPack, Musepack) opens in the system's player.

A place is a row in `places`: a file, and how many seconds into it. It's the file's because copies
differ, but there's one per item, the last. It's written every ten seconds, when it's paused, and when
something else plays. Less than a minute of a book is only a look, and keeps nothing. *Progress %* is
worked out from the place, so typing one still wins. *In progress* and *Finished* are written as edits,
as if someone had set them: worked out, they'd lose to a *Planned* typed before starting.

A book is often many files (84 for a book of 1:48), so the bar, the arrow keys and the 15 and 30
second skips go by the whole book.

**Peri** is found by its desktop entry, or as `peri` in the path, and given all of an album's files.
Peri up to 0.1 opens a window with only those; later ones show the album in the library of the Peri
that's running.

## Games

What a file is for comes from its ending where only one platform has it (`.gba`), and from the nearest
folder with a platform's name where many do (`.iso`, `.chd`). What's inside has the last word: a Wii
disc in the GameCube folder is a Wii game. A game kept as a folder, as on Vita and PS3, is known by its
`param.sfo`, and nothing else in that folder is looked at.

Titles are the file's name, read as dumps are named: "Last Story, The (Europe) (Rev 1)". The title
inside is often shorter or in capitals, so it only lends its spelling ("Pokémon"), except in folders,
whose files have no names worth reading. Codes tell copies apart from other games, but not on
cartridges: fan-made games keep the code of the one they're made from.

DS, 3DS and PSP games show their icons. Vita's are encrypted, and cartridges before the DS have none.

## People

A person is an item, of the type *Person*, so properties, views, merging and picking several work on
them as on anything else. They're worked out each time from the names on things, in memory, after
the things (`Library::items` is the things, `people` everyone, `all` both). 600 things name 1,800
people, which takes a few milliseconds. Views without types leave them out, as they do episodes.

Someone's id is made from their name, so it's the same each time without being stored. The first edit
stores a row. What's in it:

- `same_as`: other names that are theirs. Names are compared without case, accents or punctuation, so
  only what's written another way needs this: 村田沙耶香, or Murata Sayaka
- `apart`: things that name a namesake instead
- the edits any item can have

TMDB numbers people, so one name with two numbers is two people without anyone saying so. The number
also brings a picture. More about someone (when they were born, their story) is asked for when their
page is opened, and not before: nobody needs 1,800 requests. It's kept as long as films are.

**The graph** is people joined to things, and not to each other: "acted together" would be a line
between every two of a cast. Peri's layout, dragging and drawing are used as they were (`graph/`).
Only people with a part in two things or more are shown at first. The rest hang off one thing and
say nothing. Leaving a type or a part out builds it again without it, since who joins what changes.

## Changing many things

`Library::change` sets, adds to, takes from or resets one property on any number of items, and only
writes to the ones it changes. It gives back a `Before`: the edits it replaced, as they were stored.
`undo` puts those back, so undoing twenty changes one by one ends where they began. Renaming a value
and changing a property's kind give one too, with the views they changed.

A renamed value is an edit on each item that has it, over what its files or TMDB say. So something
new that comes with the old name keeps the old name. Remembering renames, and applying them to what
comes later, would need a table of its own.

**Kinds.** Values are stored as text whatever their kind, so changing one mostly means reading them
differently. Only what would read wrong is written anew: text with commas becomes several values of a
list, and a list one line. What can't be read as the new kind stays stored, unseen, and is there
again if the kind is changed back. `plan_kind` says all of that before anything happens, and the app
only asks when there's something to say. Filters keep the nearest question: "is" becomes "has".

## Matching

`online` looks movies and shows up on TMDB, manga on MangaUpdates, and books on Open Library. Which
one an item is goes in `library.db`, since a person may
have chosen it. What TMDB says about the film goes in the cache with the date, is fetched again
after five months, and is thrown away after six, which is as long as TMDB's terms let it be kept.

A wrong match looks as sure as a right one, so one is only made when nothing known speaks against
it. Titles are compared with every name TMDB has for the film. Besides the title, four things count:

- the year, give or take one. TMDB's is taken from the first showing anywhere, since its own date is
  often a cinema release a year or two after the festival people date a film by
- the length, of each file and of all of them together, since some films come in reels
- the director, from the file's name, or named anywhere in it or in the folders around it
- an IMDb or TMDB ID in the file, which settles it

The same title and year are enough if the length and director don't disagree. A year two or three
off needs a feature's length to the minute. A title that's only close, or half of one ("Someone -
Title"), needs the director too. When several films would do, one has to be better in some way and
worse in none. Anything less is shown to a person under *Films to check*. What a person chose is
never changed, unless TMDB drops the film.

**Shows** share names more often than films do. So besides the title and the year, the episodes someone
has must exist in the show, and be about as long. Only the seasons someone has are fetched. Anime is
often numbered through all its seasons, and `Film::episode` finds the 27th either way TMDB may have it.

**Manga** is known by many names, and MangaUpdates' search says which one it found. The highest volume
someone has can't be more than there are, a year in a file's name can be later than the series' but
not earlier, and authors have to agree when the files name them. A comic keeps the title its files
give it, since which of MangaUpdates' names is English isn't said. Western comics are mostly not
there, and stay as they are.

**Books** are matched with an edition on Open Library, by ISBN where there is one, which settles it.
E-books' ISBNs are often not there, so the rest go by title and author, and then by title alone,
which is only sure when it's long and nearly every edition by it is of one work. Works are there
several times over, and the one with the most editions is taken. Authors are listed in their own
script, so `author_alternative_name` is searched too: it has "Sayaka Murata" for 村田沙耶香.

It asks not to be sent hundreds of requests for one book each, so up to 25 are asked about at once.
A hundred books take about ten requests and fifteen seconds.

Anyone can edit Open Library, so a book's own file comes first, and Open Library fills in the rest.
Genres are the exception, since files have a shop's codes. They're a short list worked out from
Open Library's subjects, or from the file's when those say more. Subjects are kept as a property of
their own, without the ones in other languages or about how a book was sold. What belongs to an
edition, such as its publisher, is only taken when the ISBN is the same. A first year of publication
after the file's own is a half-made record, and left out.

Of 95 books, this matched 89 in December 2026, all of them right as far as could be told by reading
the list, left 2 to check and didn't find 4, which aren't there.

Films are searched for in widening steps, stopping once it's sure: by title and year, by title alone, by the
title without its first or last words, and through everything the director made.

On a library of 156 films, mostly arthouse, foreign and shorts, this matched 146 in December 2026, all
of them right as far as could be told by reading the list, left 9 to check and didn't find 1.

Ones that weren't found are looked for again after a month, or as soon as their title, year,
director or IDs change. Raise `matching::VERSION` when matching gets better, and they're all tried
again.

A film goes by its English title, its original one, or its original one if that's in Latin letters,
as the app is set. Both are properties too, whichever is the title, so filters on them don't change
with the setting.

**Privacy.** Nothing goes online until someone says so, in the offer above their films or in
settings. TMDB is sent titles, directors, years and IMDb IDs, MangaUpdates titles, and Open Library ISBNs,
titles and authors. Each is asked about on its own. Folder names are used to compare, and never sent.

**The key.** TMDB wants one with every request. Official builds are made with Veta's, from
`VETA_TMDB_KEY` when it's compiled, so it isn't in the source. It can still be dug out of the app,
as with any app that has one, and TMDB may shut a key that's abused. So anyone can use their own
instead, and builds without a key ask for one. If ours is ever shut, people with their own don't
notice, and a new release has a new one.

**MangaUpdates** needs no key. It asks to be credited, which settings and each comic's page do, for
reasonable spacing, which is one request a second here, and for answers to be kept. MyAnimeList was
left out: each person would need their own client ID, and it wants to review apps. AniList rules out
apps that track what someone has read.

**Open Library** needs no key either. It wants an app to say who it is, answers to be kept, and at
most one request a second, or three from an app that gives an address to write to. Veta makes do
with one.

TMDB's terms also want its logo and notice in the app, no fee for the app, and nothing it says given
to an AI.

## The app

There are three tabs, Home, Library and Graph. A page belongs to the tab it was opened from
and goes back there; the sidebar of views is the Library's alone. Settings are in neither.

What Veta hands to other apps, it can't know was watched or read. It keeps the time of each
opening in `openings`, which nothing could work out later, and leaves the status to people. *Pick
something* offers what has no status or is planned, and was never opened.

Home's lists lead to a shelf: everything with one director, genre, country or decade, which can be
made into a view. A list of people leads to their pages instead.

It holds a `Library` and draws from it. Scans and pictures run on threads that hand back results the
window takes when it's woken, so nothing waits for a disk. A view being changed is shown at once and
saved half a second after the last change.

Books show their cover, whole, standing on one line whatever their shape, and matched films their
poster. Other videos show a frame from a fifth of the way in. A view has wide cards when it has no
books and most of it has no poster, and otherwise everything else is cropped to a book's shape.

## Not built yet

In the order planned:

1. Reading comics and PDFs, then watching films.
2. Calibre import.
3. Covers and details for games. libretro has covers on GitHub and needs no key; IGDB knows more, but
   each person would need a key of their own.
4. For what plays: media keys (MPRIS on Linux), scrobbling to Last.fm, the chapters inside an `.m4b`,
   and faster speech at the same pitch, which rodio can't do.


## The EPUB reader

Rune has no HTML or CSS engine, and can't host a webview on Linux. So pages come from our fork of
Chapbook (github.com/Narwhai/chapbook, branch `veta`, MIT or Apache-2.0). It styles a chapter with
Firefox's CSS engine, breaks it into pages, and paints one into an image. `reader.rs` holds a session
of it and decides how large pages are and how they look; `app/reading.rs` turns them, keeps the place
and handles links; `view/reader.rs` draws what's around them.

- **Which book is open follows from the page that's shown** (`Page::Reading`). Every way to it opens
  the book and every way from it keeps the place, without each having to remember to.
- **Size** scales everything, by laying out a smaller page and painting it larger. A book that gives
  its sizes in points or pixels follows too.
- **A place** has the words around it as well as the count of characters, so it's found again in
  another edition. In `places`, `at` is how much of the book is behind it and `words` the rest. It's
  kept from the third page turned on: fewer are only a look.
- **Speed**, over 78 books: a book opens in 50 ms, nine in ten chapters lay out in under 60 ms and the
  slowest in 400, and a page paints in 1 or 2. The next chapter is laid out while a page is read, so
  this all happens in the window's own thread.
- **Fonts:** a book's own come first. Where it asks for one that isn't installed, the next in its list
  is taken, and Literata, which comes with Veta, stands in for "serif". What a system calls its serif
  can't be trusted: here it was a symbol font.

The fork was compared with Chrome on those 78 books, and every one of their 33 million characters is on
a page, none of them past its edge. What it adds to Chapbook: superscripts, small capitals, case,
first letters, hanging indents, list markers, block and image sizes, images and formulas inside a
line, floats that shrink to fit, and margins at the start of a chapter. Still missing there:

- borders and backgrounds on inline text, `position`, and background images
- a table row taller than what's left of the page moves to the next one whole
- hyphenation in other languages than English
- vertical text

**Highlights** are items, so views, filters, properties, picking and undo work on them as on anything
else, and a note and a color are two of their properties. Their rows in `highlights` say what can't
be edited: the file, the words and where they are. Like places they're kept by file and never by
item, so they go along when copies are merged or split. In memory they come last, after things and
people, and are put together again whenever a book changes, since they go by its title and authors.
Views that don't name types leave them out.

A highlight in the file it was made in is where its characters are counted. In any other, its
neighbors lead near it and its own words are looked for from there, whatever their spaces,
hyphens and quotes. One that isn't found is still listed, but not painted. It takes all of a word
that a selection cuts.

Going to a highlight, a search result or a note is only a look: the place in the book stays where it
was until three pages are turned from there.

**Footnotes.** Hardly any book marks its notes as EPUB has it, so a link is taken for one when it's a
number or a sign that doesn't start its paragraph, and leads to text that starts with the same one, is
that far down a numbered list, or links back. Over the 78 books that finds 5,500 notes and, as far as
samples of each could tell, none of the page numbers in their indexes. What isn't sure is followed as
a link.

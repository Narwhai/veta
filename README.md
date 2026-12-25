# Veta

A library for the media and documents on your disk: movies, ebooks, and later PDFs, comics and
the rest. You build views over it with filters, sorts and groups, as in Obsidian's Bases, and add
properties of your own. It grew out of [Peri](https://github.com/Narwhai/peri), which does this
for music.

Your files are only read, never moved, renamed or changed.

**Status:** early. The app shows ebooks (EPUB), PDFs, comics and manga (CBZ), films, shows and other
videos. EPUBs are read in Veta itself, and albums and audiobooks play in it. The rest opens in your
usual apps. See
[docs/design.md](docs/design.md) for the design, the decisions behind it and what's next.

## Run

Building needs Rust 1.95 or newer, and on Linux `libxkbcommon`, `wayland` and `alsa-lib`. Reading videos needs
FFmpeg (`ffprobe` and `ffmpeg`).

```sh
cargo run --release -p veta
```

- **Home** has what you're in the middle of, what you opened and added last, something to pick that
  you haven't started, and what your library is made of. Press a director, genre, country or decade
  for everything it has. *Continue* shows what's in progress. Audiobooks get there by
  themselves; right-click anything else to mark it.
- **Views** are in the Library tab's sidebar. Each keeps its own types, filters, sorts, grouping and layout.
  Right-click one to rename, duplicate or delete it, and drag to reorder.
- **Shows and comics** are one card each, with their episodes or volumes on their page. Mark what
  you've finished, and *Watch* or *Read* opens the next one. They're put together by their files'
  names, such as `Show S01E02` or `Manga v03`. Change an episode's or volume's *Series* to move it.
- **Books** (EPUB) open here, on the page you left, one page or two side by side. After a few pages
  they're *In progress* and on Home, and on the last page they're *Finished*.
  - Turn pages with the arrow keys, Space, the wheel, or a press near an edge. The bar at the bottom
    shows where chapters start; press it to go anywhere.
  - T opens the contents and Ctrl+F searches the book. After following a link or the contents, Alt+←
    leads back to where you were.
  - *Aa* sets the size, typeface, spacing, width and paper, for every book. Ctrl+= and Ctrl+- change
    the size.
  - Drag to select text, or double-click a word. Then pick a color to highlight it, or press N to
    write a note about it. H highlights in the color you used last. Press a highlight to change it,
    and H with nothing selected lists all of them beside the page.
  - A footnote shows right where it's referred to, and only leads to the notes if you ask it to.
- **Highlights** are listed on their book's page and in a view of their own, which filters, sorts and
  groups them like anything else. They can have a rating or your own properties, and be copied as
  Markdown with their notes. They're in Veta's library and not in the file, and stay with the
  book when its file is replaced by another edition.
- **Albums** are one card each, with their songs on their page, put together by their tags. They play
  here, without gaps between songs. Right-click an album or a song for *Play next* or *Play after*,
  which put it right after what's playing or at the end of the queue. If you have
  [Peri](https://github.com/Narwhai/peri), *Open in Peri* shows an album there, with everyone credited
  on it.
- **Audiobooks** go on from where you left them, and the bar covers the whole book, however many files
  it's in. After a minute they're *In progress* and on Home, and at the end they're *Finished*. They're
  told from music by their genre, their folder or `.m4b`. Recordings of 20 minutes or more keep their
  place too.
- **The queue** (Q) lists what's next. Drag to reorder, double-click to play, and pin it to keep it
  beside the page. It's still there the next time you open Veta, paused.
- MP3, FLAC, Ogg Vorbis, AAC, ALAC, WAV and AIFF play here. Opus and the rest open in your usual player.
- **People** are everyone your books, films and albums name. Press a name to see all they did, whatever
  it was, and who they often did it with. Give them a rating, notes or your own properties. Two names
  for one person can be joined with *Merge…*, and right-clicking something on their page says it's by
  a namesake. The *People* view filters, sorts and groups them like anything else.
- **The Graph tab** joins people to what they had a part in, so what's by the same people sits
  together. It starts with those who had a part in two things or more. Turn types and parts on and
  off, drag to arrange, and press anything to open it.
- **Games** for consoles are told by their files' endings, or by their folder for discs, named as
  EmulationStation has them (`gba`, `psx`, `gc`). Updates, add-ons, BIOS files and saves are left out.
  They open in the emulator your system has for them.
- **An item's page** has its properties. Press a value to change it. An edited one can go back to
  what the file says, and the file itself is never touched. *Add property* takes one of yours or
  makes a new one.
- **Several at once:** Ctrl+click things, or press the box that shows as you point at one. From then
  on a click picks; Shift+click takes everything in between and Ctrl+A all of the view. *Edit
  properties…* changes a property on all of them, and says what they have in common first. Right-click
  a group's heading to pick all of it.
- **A property's page** lists every value it has, to rename or take away everywhere. Renaming one to
  another's name makes them one, and views that filter by it follow. Press a property's name to get
  there, or right-click a value. Your own properties can change kind there too: text to a list, say.
  Veta says what that does to their values first.
- Changes to many things at once can be undone from the message that says so.
- **Films** can be looked up on [TMDB](https://www.themoviedb.org) for posters, directors, casts and
  more. It's off until you turn it on, and sends TMDB only titles, directors,
  years and IMDb IDs. The ones Veta
  isn't sure about wait under *to check*. They go by their English or original titles, as you
  set.
- **Manga** can be looked up on [MangaUpdates](https://www.mangaupdates.com) for authors, genres,
  descriptions and how many volumes there are. It's off until you turn it on, needs no key, and sends
  MangaUpdates only titles.
- **Books** can be looked up on [Open Library](https://openlibrary.org) for genres, subjects,
  descriptions, covers, original titles and when they first came out. It's off until you turn it on,
  needs no key, and sends Open Library only ISBNs, titles and authors.
- **Two copies** of the same thing become one with *Merge…* on its page, which first shows what looks
  alike. Only Veta's list changes, never the files. A file can be given its own page again.
- **Keys:** arrows move through a view, Enter opens an item's page and Ctrl+Space picks it. `/` or Ctrl+F searches,
  Ctrl+O opens or plays it, Escape goes back. Ctrl+1 to Ctrl+3 switch tabs.
  While something plays: Space pauses, Ctrl+←/→ go to the previous or next song, Shift+←/→ go 5 seconds
  back or on, and S, R, M and Q are shuffle, repeat, mute and the queue.

There's a command-line tool for the same library, too:

```sh
cargo run --release -p veta-cli -- add ~/Books ~/Videos
cargo run --release -p veta-cli -- list --type movie --sort year --columns year,director,duration
cargo run --release -p veta-cli -- list --view books --group author
cargo run --release -p veta-cli -- set "solenoid" rating 9.5
cargo run --release -p veta-cli -- show solenoid
```

The library is kept in `~/.local/share/veta` on Linux, `~/Library/Application Support/veta` on
macOS and `%APPDATA%\veta` on Windows. `VETA_DATA` puts it elsewhere.

### The TMDB key

Looking films up needs a TMDB API key. A build you make yourself has none, so either paste
[your own](https://www.themoviedb.org/settings/api) in settings (they're free), or build with one:

```sh
VETA_TMDB_KEY=... cargo build --release -p veta
```

Never commit a key. `veta-cli match` takes one from the same variable and lists what it matched.

This product uses the TMDB API but is not endorsed or certified by TMDB. Details of manga come from
[MangaUpdates](https://www.mangaupdates.com), and those of books from
[Open Library](https://openlibrary.org), a project of the Internet Archive.

## Licence

GPL-3.0-or-later.

Books are laid out by a [fork](https://github.com/Narwhai/chapbook) of
[Chapbook](https://github.com/ophymx/chapbook), which is MIT or Apache-2.0. The typeface that comes
with Veta is [Literata](https://github.com/googlefonts/literata), under the
[SIL Open Font License](crates/veta/assets/fonts/OFL.txt).

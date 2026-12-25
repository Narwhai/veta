# Agent notes for Veta

Read [docs/design.md](docs/design.md) before changing how items, files or values are stored.

## Layout

- `crates/veta-core`: the library, with no user interface. `value` and `property` say what values
  are, `query` evaluates views, `extract` reads files and their names, `scan` looks through folders,
  `library` is the database, `library/change.rs` changes many things at once so it can be undone, and
  `library/series.rs` puts episodes and volumes in their series. An album's songs are its files.
  `library/people.rs` works out who there is from the names on things, and `library/highlights.rs`
  has what's marked in books, which are items too.
  `online` looks films and shows up on TMDB, manga up on MangaUpdates and books up on Open Library,
  and decides which one an item is.
- `crates/veta`: the app, built with Rune. `app` is its state and everything that changes it, `view`
  draws it, `art` loads covers, posters and stills. `app/home.rs` works out what Home shows,
  `graph/` is the Graph tab's model and layout, `player/` the sound and the queue, which
  `app/playing.rs` drives, `reader.rs` a book that's open, with its highlights in `reader/marks.rs`, which `app/reading.rs`
  drives,
  `app/picking.rs` is about changing several things at once, and `app/managing.rs` about a property's
  own page. The
  look and many controls come from Peri (`~/Repos/peri`).
- `crates/veta-cli`: drives the core from a terminal, for development.

## Rules

- Never write to, move or delete a person's files.
- `library.db` holds only what can't be worked out again. Anything that can goes in `cache.db`.
- Nothing goes online unless the person turned it on. Tests and snapshots never do: they use a
  stand-in server on this machine.
- Never commit a TMDB key. `.env` is ignored and is the place for one.
- TMDB's terms rule out AI features built on what it says, so don't add any.
- Scans never touch the database; `Library::apply` does, in one transaction.
- A schema change is a new migration step in `library/schema.rs`, with a test that opens the old one.
- When reading a file gives something new, raise `extract::VERSION` so files are read again.

## Books

They're laid out by our fork of Chapbook (`~/Repos/chapbook`, branch `veta`), pinned by commit in
`crates/veta/Cargo.toml`. To work on both, point that at the folder with `path = ` and put the new
commit back once it's pushed. Its own tests are `cargo test -p chapbook-layout -p chapbook-reader`.

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
```

Try changes to reading or matching on a real library too, kept apart from the person's own:
`VETA_DATA=$(mktemp -d) cargo run --release -p veta-cli -- add <folder>`, then `coverage`.

`VETA_TMDB_KEY=... VETA_DATA=<copy> cargo run --release -p veta-cli -- match` lists what was matched,
what's unsure and what wasn't found. Read all of it after changing `online/matching.rs`,
`online/books.rs` or `online/manga.rs`. `copies` lists what looks like the same thing twice.

Look at interface changes. `src/main.rs` lists the scenes, and `VETA_DATA` has to be a copy, since
scenes change views:

```sh
VETA_DATA=<copy> cargo run -p veta -- --snap out.png --scene item --settle --size 1180x780 --scale 1.5
```

`crates/veta/src/tests.rs` drives the window by pointer and keyboard. Add to it when something new
can be pressed.

## Version control: this is a Jujutsu (jj) repo

It's colocated, so a `.git` directory exists too, but use `jj` for day-to-day work.

- Check state with `jj st` and `jj log`. The working copy is itself a commit; there's no staging.
- Describe work with `jj describe -m "..."` and start the next with `jj new`. Keep commits small.
- Use bookmarks for branches, and `jj workspace add <path>` for parallel work.
- Don't run mutating git commands.

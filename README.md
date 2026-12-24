# Veta

A library for the media and documents on your disk: movies, ebooks, and later PDFs, comics and
the rest. You build views over it with filters, sorts and groups, as in Obsidian's Bases, and add
properties of your own. It grew out of [Peri](https://github.com/Narwhai/peri), which does this
for music.

Your files are only read, never moved, renamed or changed.

**Status:** the library core works, with a command-line tool to drive it. There's no app yet. See
[docs/design.md](docs/design.md) for the design, the decisions behind it and what's next.

## Try it

Building needs Rust 1.95 or newer. Reading videos needs `ffprobe`, which comes with FFmpeg.

```sh
cargo run --release -p veta-cli -- add ~/Books ~/Videos
cargo run --release -p veta-cli -- list --type movie --sort year --columns year,director,duration
cargo run --release -p veta-cli -- list --view books --group author
cargo run --release -p veta-cli -- set "solenoid" rating 9.5
cargo run --release -p veta-cli -- show solenoid
```

The library is kept in `~/.local/share/veta` on Linux, `~/Library/Application Support/veta` on
macOS and `%APPDATA%\veta` on Windows. `--data` or `VETA_DATA` puts it elsewhere.

## Licence

GPL-3.0-or-later.

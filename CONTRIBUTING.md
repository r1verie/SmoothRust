# Changing Smooth Desktop

Start with [docs/DESIGN.md](docs/DESIGN.md); it is short and says which rules must hold.

## Building

[Rust](https://rustup.rs) and the Visual Studio C++ build tools are all that is needed.

```
cargo build -p smooth-shell --profile fast     builds in seconds, runs like the release
target\fast\SmoothRust.exe --try           beside your taskbar, no keys taken
```

Please use `--try` while working. If you do hide the taskbar and something goes wrong, `SmoothRust --restore` brings it back.

## Before you send a change

```
cargo test --workspace
```

- Logic belongs in `core`, with a test. A bug that can be tested gets a test that failed before the fix.
- A change to a view comes with a picture: `SmoothRust --render home out.png`, dark and light, and once with `pl`, since Polish texts are longer.
- Nothing may run while nothing happens. After a change to timers or animations, look at the processor time of an idle copy.
- Anything near the taskbar must survive `taskkill /F` at any moment.
- `unsafe` stays in `platform`, `compose` and the few window files of `shell`, close to the call that needs it.
- Texts of the interface go through `tr("…")`. English is the key; every other language is a file in `crates/core/src/lang`, one line each.
- New dependencies need a reason. There are few on purpose.

## Making a release

1. Write a section `## x.y.z` at the top of [CHANGELOG.md](CHANGELOG.md).
2. Set the same version in `Cargo.toml`, and run `cargo check` so that `Cargo.lock` follows.
3. Test, build with `cargo build --release -p smooth-shell`, and try the build.
4. Commit, push, and publish the very file that was tried:
   `gh release create vx.y.z target/release/smooth-desktop.exe --title "Smooth Desktop x.y.z" --notes-file notes.md`

Every copy with *Auto-update* on puts the new version in place by itself, most of them within a day. The file must be called `smooth-desktop.exe`. To take a release back,
delete it on GitHub and publish a higher number: nobody goes back to a lower one.

## Reporting a problem

Say which build of Windows you have (`winver`), how many screens and at what scaling, and whether it also happens with `--try`. If it ended by itself,
add `%LOCALAPPDATA%\Smooth Desktop\crash.txt`.

## Licence

Contributions to `motion`, `shapes` and `compose` are under MIT or Apache-2.0, at the choice of whoever uses them; `files`, `tasks`, `picker` and `common` are under MIT or Apache-2.0 like WinRust, where they come from; everything else is under GPL-3.0.

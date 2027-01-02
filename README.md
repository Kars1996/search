<div align="center">

<img src="assets/banner.png" alt="Marker, fast, lightweight file search for Windows" width="100%">

**Press a shortcut, type part of a name, open the file.**

[![ci](https://github.com/Kars1996/search/actions/workflows/ci.yml/badge.svg)](https://github.com/Kars1996/search/actions/workflows/ci.yml) [![security](https://github.com/Kars1996/search/actions/workflows/security.yml/badge.svg)](https://github.com/Kars1996/search/actions/workflows/security.yml) [![License](https://img.shields.io/badge/license-AGPL--3.0-blue)](LICENSE) [![Status](https://img.shields.io/badge/status-early-orange)](#status)

</div>

---

Marker finds files on Windows by name. It's written in Rust, draws its window with [GPUI](https://github.com/zed-industries/gpui), and has its own search engine.

## Use it

Press <kbd>Win</kbd> <kbd>Space</kbd> anywhere, or click the icon next to the clock.

| Keys | What they do |
|---|---|
| <kbd>↑</kbd> <kbd>↓</kbd> | Pick a file. With nothing typed, <kbd>↓</kbd> shows your newest files |
| <kbd>Enter</kbd> | Open it |
| <kbd>Ctrl</kbd> <kbd>Enter</kbd> | Show it in its folder |
| <kbd>Ctrl</kbd> <kbd>C</kbd> | Copy its path |
| <kbd>Tab</kbd> | Show every result in a larger panel |
| <kbd>Page Up</kbd> <kbd>Page Down</kbd> | Move a page in the panel |
| <kbd>Esc</kbd> | Go back to the small window, then close |
| <kbd>Ctrl</kbd> <kbd>,</kbd> | Open the settings |
| <kbd>Ctrl</kbd> <kbd>Q</kbd> | Quit Marker |

Type words in any order. Each one has to be somewhere in the path, and at least one in the name, so `main marker` finds `marker\src\main.rs`.

Windows keeps <kbd>Win</kbd> <kbd>Space</kbd> for switching the keyboard language. Marker takes the shortcut over with a keyboard hook, which looks for that one combination and stores nothing. You can pick another shortcut in the settings.

## Folder rules

The settings have a list of folders, each with what to do with the files in it: show them, show them last, or skip them. A rule is for one folder, or for every folder with the same name. It counts for everything inside, until a folder in there has a rule of its own. Nothing in a skipped folder is read, so you can't show one of the folders in it.

At first `node_modules` and `.git` are skipped, and `AppData`, `Windows` and `Program Files` come last. Hidden files also come last.

## Status

Early. There's nothing to install yet.

The first start reads your drives, which takes about a minute. After that Marker keeps the list, and your settings, in `%LOCALAPPDATA%\Marker` and follows the change journal that Windows keeps on NTFS drives, so new files show up within a second while it's open. Drives without that journal are read again every ten minutes while it's open. The list never leaves your computer.

## Develop

You need Windows 10 or 11, [rustup](https://rustup.rs) and the C++ build tools from Visual Studio. rustup gets the right Rust version the first time you build.

```powershell
cargo run -p marker
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

`crates/engine` reads the drive and searches it, and `crates/app` is the program around it. To time the engine on your own drive:

```powershell
cargo run --release -p marker-engine --example measure -- C:\
```

## Security

Report problems in private, as [SECURITY.md](SECURITY.md) says. Every pull request is checked for known vulnerabilities in the crates, their licences, unsafe workflow settings and common mistakes in the code.

## License

[AGPL-3.0](LICENSE). The fonts are under the [SIL Open Font License](crates/app/assets/fonts/OFL.txt), and most icons come from [Font Awesome Free](https://fontawesome.com/license/free), which is CC BY 4.0.

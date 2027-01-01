<div align="center">

<img src="assets/banner.png" alt="Marker, fast, lightweight file search for Windows" width="100%">

**Press a shortcut, type part of a name, open the file.**

[![ci](https://github.com/Kars1996/search/actions/workflows/ci.yml/badge.svg)](https://github.com/Kars1996/search/actions/workflows/ci.yml) [![security](https://github.com/Kars1996/search/actions/workflows/security.yml/badge.svg)](https://github.com/Kars1996/search/actions/workflows/security.yml) [![Status](https://img.shields.io/badge/status-early-orange)](#status)

</div>

---

Marker finds files on Windows by name. It's written in Rust, draws its window with [GPUI](https://github.com/zed-industries/gpui), and has its own search engine.

## Status

Early. There's nothing to install yet.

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

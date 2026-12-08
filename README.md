# Zeroxide Framework

The `zeroxide` crate turns a [Laravel Rust](https://laravel.com/rust) application into a console application. It's the framework behind the [Zeroxide](https://github.com/ryangjchandler/laravel-zeroxide) template, which is where to start a new application.

## What it does

- Running the binary without a command lists the commands, instead of starting Laravel Rust's HTTP server.
- `--version` prints your application's name and version, instead of Laravel Rust's.
- A `file` cache store keeps values and locks as files, so they last between runs and the scheduler's `without_overlapping` works across separate `schedule:run` processes without a database or Redis.
- The `file` store is the default when `CACHE_STORE` isn't set, instead of `memory`.
- `app:rename` renames a new application's package, binary, `APP_NAME`, and docs. It's offered in debug builds while the package still has the template's name, `application`, so it disappears once it has run.
- An `about` command shows the application's name and version, the Laravel Rust version, the environment, and where the cache lives.

## Usage

```toml
[dependencies]
laravel-rust = { version = "0.3", default-features = false }
zeroxide = "0.3"
```

```rust
// src/main.rs
use std::process::ExitCode;

fn main() -> ExitCode {
    zeroxide::run!(app::configure())
}
```

```rust
// src/app.rs
use laravel::foundation::ApplicationBuilder;

pub fn configure() -> ApplicationBuilder {
    zeroxide::configure!()
}
```

`configure!` returns Laravel Rust's `ApplicationBuilder` with `ZeroxideServiceProvider` registered, so chain any `with_*` method on it. Your own callbacks run after the provider and can replace its defaults. Both macros read your package's name and version from your `Cargo.toml`.

## The file cache store

Each operation holds an operating-system file lock on the store's directory, so `add`, increments, compare-and-swap, and locks stay atomic across processes on one machine. It doesn't coordinate several machines, and network file systems may not honor its locks.

| Build | Directory |
| --- | --- |
| Debug | `storage/framework/cache` under the application's base path |
| Release on Linux | `$XDG_CACHE_HOME/<name>`, or `~/.cache/<name>` |
| Release on macOS | `~/Library/Caches/<name>` |
| Release on Windows | `%LOCALAPPDATA%\<name>` |

`<name>` is the package name. Without a user cache directory, release builds fall back to `storage/framework/cache`. To use another directory, replace the store in your application's `with_config`:

```rust
use laravel::config::cache::StoreConfig;

zeroxide::configure!().with_config(|config, _| {
    config.cache.add_store("file", StoreConfig::custom("file").settings(std::path::PathBuf::from("/var/cache/acme")));
})
```

## Releasing

Bump `version` in `Cargo.toml`, commit, then push a matching tag such as `v0.3.1`. The publish workflow checks that the tag matches the version, and that the version follows the `laravel-rust` requirement as [Versions](#versions) describes, then publishes the crate with crates.io's [trusted publishing](https://crates.io/docs/trusted-publishing), so it needs no API token. After publishing, it creates a GitHub release for the tag with generated notes. It runs in a GitHub environment named `release`, where you can add protection rules such as required reviewers.

## Versions

`zeroxide`'s minor version follows Laravel Rust's: `zeroxide` 0.3.x works with `laravel-rust` 0.3.x, and `zeroxide` 0.4.0 will follow `laravel-rust` 0.4. Patch releases are independent, so `zeroxide` 0.3.2 doesn't need `laravel-rust` 0.3.2. To upgrade an application, change both crates to the same minor version.

## License

MIT.

//! The framework behind [Zeroxide](https://github.com/ryangjchandler/laravel-zeroxide), a template
//! for console applications built with Laravel Rust.
//!
//! An application configures itself with [`configure!`] and runs with [`run!`]:
//!
//! ```no_run
//! use std::process::ExitCode;
//!
//! fn main() -> ExitCode {
//!     zeroxide::run!(zeroxide::configure!())
//! }
//! ```
//!
//! [`ZeroxideServiceProvider`] does the rest. Running the binary without a command lists the
//! commands instead of starting an HTTP server, and the `file` cache store keeps values and the
//! scheduler's locks between runs.

mod cache;
mod commands;
mod provider;
mod rename;

use std::ffi::OsString;
use std::process::ExitCode;

use laravel::Application;
use laravel::foundation::ApplicationBuilder;

pub use cache::{FileStore, user_cache_directory};
pub use provider::ZeroxideServiceProvider;

/// The application's package, from its `Cargo.toml`.
///
/// [`package!`] reads it in the application's crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Package {
    /// The package name, which is also the binary's name.
    pub name: &'static str,
    /// The package version.
    pub version: &'static str,
}

/// The calling crate's [`Package`], read from its `Cargo.toml`.
#[macro_export]
macro_rules! package {
    () => {
        $crate::Package {
            name: env!("CARGO_PKG_NAME"),
            version: env!("CARGO_PKG_VERSION"),
        }
    };
}

/// Start configuring a console application for the calling crate. See [`configure()`].
#[macro_export]
macro_rules! configure {
    () => {
        $crate::configure($crate::package!())
    };
}

/// Run a console application for the calling crate. See [`run()`].
#[macro_export]
macro_rules! run {
    ($builder:expr) => {
        $crate::run($crate::package!(), $builder)
    };
}

/// Start configuring a console application, with [`ZeroxideServiceProvider`] registered.
///
/// The application may chain any of Laravel Rust's `with_*` methods on the result. Its own
/// callbacks run after the provider, so they can replace any of its defaults.
pub fn configure(package: Package) -> ApplicationBuilder {
    Application::configure().with_providers(move |providers| {
        providers.add(ZeroxideServiceProvider::new(package));
    })
}

/// Run the command given on the command line.
///
/// `-V` and `--version` before the command print the application's name and version. Laravel
/// Rust's own flag prints the framework's version, so this answers it before the framework runs.
/// Everything else goes to [`ApplicationBuilder::run`].
#[must_use = "return the exit code from `main`"]
pub fn run(package: Package, builder: ApplicationBuilder) -> ExitCode {
    match version_request(std::env::args_os().skip(1)) {
        Some(Output::Shown) => println!("{} {}", package.name, package.version),
        Some(Output::Quiet) => {}
        None => return builder.run(),
    }

    ExitCode::SUCCESS
}

#[derive(Debug, PartialEq, Eq)]
enum Output {
    Shown,
    Quiet,
}

/// Whether the options before the command ask for the version, as the framework's flag would...
fn version_request(arguments: impl IntoIterator<Item = OsString>) -> Option<Output> {
    let options: Vec<OsString> = arguments
        .into_iter()
        .take_while(|argument| argument.to_str().is_some_and(|argument| argument.starts_with('-')))
        .collect();

    if !options.iter().any(|option| option == "-V" || option == "--version") {
        return None;
    }

    if options.iter().any(|option| option == "-q" || option == "--quiet") {
        Some(Output::Quiet)
    } else {
        Some(Output::Shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(arguments: &[&str]) -> Option<Output> {
        version_request(arguments.iter().map(OsString::from))
    }

    #[test]
    fn the_version_flag_works_only_before_the_command() {
        assert_eq!(request(&["--version"]), Some(Output::Shown));
        assert_eq!(request(&["-v", "-V"]), Some(Output::Shown));
        assert_eq!(request(&["-q", "--version"]), Some(Output::Quiet));
        assert_eq!(request(&["inspire", "--version"]), None);
        assert_eq!(request(&[]), None);
    }
}

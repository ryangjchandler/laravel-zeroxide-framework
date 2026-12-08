use std::io::IsTerminal;
use std::path::PathBuf;

use laravel::config::DriverSettings;
use laravel::config::cache::{Cache, StoreConfig};
use laravel::console::{Console, clap, commands, escape_markup};
use laravel::container::Inject;

use crate::Package;

/// List the available commands.
///
/// Laravel Rust runs `serve` when the binary gets no command. A console application has no HTTP
/// server, so this takes over that name and lists the commands instead, as `list` does.
#[derive(clap::Parser)]
#[command(name = "serve", hide = true)]
pub(crate) struct ListCommands;

#[laravel::console::command]
impl ListCommands {
    async fn handle(self, console: &mut Console) {
        let help = commands().render_help();

        if shows_colors() {
            console.line(help.ansi().to_string().trim_end());
        } else {
            console.line(help.to_string().trim_end());
        }
    }
}

/// Whether stdout shows colors, by the rules `list` follows...
fn shows_colors() -> bool {
    std::io::stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
        && std::env::var_os("TERM").is_none_or(|term| term != "dumb")
}

/// How wide `about` lines up its values, as Laravel's `about` does...
const WIDTH: usize = 60;

/// Display basic information about the application.
#[derive(clap::Parser)]
#[command(name = "about")]
pub(crate) struct About;

#[laravel::console::command]
impl About {
    async fn handle(self, console: &mut Console, package: Inject<Package>) {
        let config = laravel::config();
        let mut rows = vec![
            ("Application", format!("{} {}", package.name, package.version)),
            ("Laravel Rust", laravel::VERSION.to_owned()),
            ("Environment", config.app.env.to_string()),
            ("Debug", config.app.debug.to_string()),
            ("Cache store", config.cache.default.clone()),
        ];

        if let Some(path) = file_cache_path(&config.cache) {
            rows.push(("File cache", path.display().to_string()));
        }

        for (label, value) in rows {
            let dots = ".".repeat(WIDTH.saturating_sub(label.len() + value.chars().count()).max(3));

            console.markup(format!("  {label} <fg=gray>{dots}</> {}", escape_markup(&value)));
        }
    }
}

/// Where the `file` store keeps its files, including a path the application set itself...
fn file_cache_path(cache: &Cache) -> Option<&PathBuf> {
    let Some(StoreConfig::Custom(store)) = cache.stores.get("file") else {
        return None;
    };

    DriverSettings::downcast::<PathBuf>(store.settings.as_ref(), "cache store `file`").ok()
}

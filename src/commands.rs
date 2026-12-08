use std::io::IsTerminal;

use laravel::console::{Console, clap, commands};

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

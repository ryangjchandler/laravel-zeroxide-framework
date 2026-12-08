use std::path::{Path, PathBuf};

use laravel::ErrorContext as _;
use laravel::console::{Console, clap};
use laravel::container::Inject;

use crate::Package;

/// The package name a new application starts with, which `app:rename` replaces.
pub(crate) const TEMPLATE_NAME: &str = "application";

/// Rename the application.
#[derive(clap::Parser)]
#[command(name = "app:rename")]
pub(crate) struct Rename {
    /// The new package and binary name, such as `acme`.
    name: Option<String>,
}

#[laravel::console::command]
impl Rename {
    async fn handle(self, console: &mut Console, package: Inject<Package>) -> laravel::Result<u8> {
        let name = match self.name {
            Some(name) => name,
            None => {
                console
                    .ask("What should the application be called?")
                    .placeholder("acme")
                    .required(true)
                    .validate(|name: &String| validate(name))
                    .await?
            }
        };

        if let Err(message) = validate(&name) {
            console.error(message);

            return Ok(1);
        }

        let directory = std::env::current_dir().context("failed to read the current directory")?;
        let Some(root) = project_root(&directory, package.name) else {
            console.error(format!(
                "Couldn't find the `Cargo.toml` for `{}`. Run this command from inside the project.",
                package.name
            ));

            return Ok(1);
        };

        rename_project(&root, package.name, &name)?;

        console.success(format!("Renamed the application to `{name}`."));
        console.note(
            "Next steps",
            format!("Run `cargo run` to rebuild the binary as `{name}`, then commit the changes."),
        );

        Ok(0)
    }
}

/// The closest directory at or above `directory` whose `Cargo.toml` declares the package...
fn project_root(directory: &Path, package: &str) -> Option<PathBuf> {
    directory
        .ancestors()
        .find(|candidate| {
            std::fs::read_to_string(candidate.join("Cargo.toml"))
                .is_ok_and(|manifest| package_name(&manifest) == Some(package))
        })
        .map(Path::to_path_buf)
}

/// Rename the package in the project at `root` from `current` to `name`, with its `APP_NAME` and
/// the mentions of it in the README, `AGENTS.md`, and `docs/`.
pub(crate) fn rename_project(root: &Path, current: &str, name: &str) -> laravel::Result<()> {
    let manifest = read(root, "Cargo.toml")?;
    let title = title(name);

    write(
        root,
        "Cargo.toml",
        &replace_line(
            &manifest,
            &format!("name = \"{current}\""),
            &format!("name = \"{name}\""),
            1,
        ),
    )?;

    if root.join("Cargo.lock").exists() {
        let lock = read(root, "Cargo.lock")?;
        write(
            root,
            "Cargo.lock",
            &replace_line(
                &lock,
                &format!("name = \"{current}\""),
                &format!("name = \"{name}\""),
                usize::MAX,
            ),
        )?;
    }

    for file in [".env.example", ".env"] {
        if root.join(file).exists() {
            let env = read(root, file)?;
            write(
                root,
                file,
                &replace_prefixed(&env, "APP_NAME=", &format!("APP_NAME={}", env_value(&title))),
            )?;
        }
    }

    for file in documents(root)? {
        let document = read(root, &file)?;
        write(root, &file, &rename_mentions(&document, name, &title))?;
    }

    Ok(())
}

fn validate(name: &str) -> Result<(), &'static str> {
    if name.is_empty() || name.len() > 64 {
        return Err("Use between 1 and 64 characters.");
    }

    if !name.starts_with(|character: char| character.is_ascii_alphabetic()) {
        return Err("Start the name with a letter.");
    }

    if !name
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err("Use only letters, numbers, `-`, and `_`.");
    }

    if name == "app" {
        return Err("`app` is the library's name, so choose another.");
    }

    if name == "zeroxide" {
        return Err("`zeroxide` is the framework crate's name, so choose another.");
    }

    Ok(())
}

fn package_name(manifest: &str) -> Option<&str> {
    manifest
        .lines()
        .skip_while(|line| line.trim() != "[package]")
        .find_map(|line| line.trim().strip_prefix("name = \"")?.strip_suffix('"'))
}

/// `acme-cli` becomes `Acme Cli`...
fn title(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut characters = word.chars();
            characters.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + characters.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The README, `AGENTS.md`, and every page in `docs/` that exist...
fn documents(root: &Path) -> laravel::Result<Vec<String>> {
    let mut documents: Vec<String> = ["README.md", "AGENTS.md"]
        .into_iter()
        .filter(|file| root.join(file).exists())
        .map(String::from)
        .collect();

    if root.join("docs").is_dir() {
        let mut pages: Vec<String> = std::fs::read_dir(root.join("docs"))
            .context("failed to read `docs`")?
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|file| file.ends_with(".md"))
            .map(|file| format!("docs/{file}"))
            .collect();
        pages.sort();
        documents.extend(pages);
    }

    Ok(documents)
}

/// Name the app where a document names it, keeping mentions of the Zeroxide template itself, and
/// drop the instructions for this command...
fn rename_mentions(contents: &str, name: &str, title: &str) -> String {
    let contents = without_rename_instructions(contents);
    let contents = replace_word(&contents, "Zeroxide", title, |rest| {
        rest.starts_with(" template") || rest.starts_with(" repository")
    });

    replace_word(&contents, "acme", name, |_| false)
}

fn without_rename_instructions(contents: &str) -> String {
    let mut skipping = false;
    let mut after_block = false;

    contents
        .split_inclusive('\n')
        .filter(|line| {
            let text = line.trim();
            let blank_after_block = std::mem::take(&mut after_block) && text.is_empty();

            if text == "<!-- app:rename -->" {
                skipping = true;
            } else if text == "<!-- /app:rename -->" {
                skipping = false;
                after_block = true;
                return false;
            }

            !skipping && !blank_after_block && !text.contains("src/console/rename.rs")
        })
        .collect()
}

/// Replace `word` where it stands alone, unless `keep` matches the text after it...
fn replace_word(contents: &str, word: &str, to: &str, keep: impl Fn(&str) -> bool) -> String {
    let is_word = |character: char| character.is_ascii_alphanumeric() || matches!(character, '-' | '_');
    let mut result = String::with_capacity(contents.len());
    let mut rest = contents;

    while let Some(index) = rest.find(word) {
        result.push_str(&rest[..index]);
        let after = &rest[index + word.len()..];

        if result.ends_with(is_word) || after.starts_with(is_word) || keep(after) {
            result.push_str(word);
        } else {
            result.push_str(to);
        }

        rest = after;
    }

    result.push_str(rest);
    result
}

fn env_value(value: &str) -> String {
    if value.contains(' ') {
        format!("\"{value}\"")
    } else {
        value.to_owned()
    }
}

fn replace_line(contents: &str, from: &str, to: &str, limit: usize) -> String {
    let mut replaced = 0;

    map_lines(contents, |line| {
        if replaced < limit && line == from {
            replaced += 1;
            to.to_owned()
        } else {
            line.to_owned()
        }
    })
}

fn replace_prefixed(contents: &str, prefix: &str, to: &str) -> String {
    map_lines(contents, |line| {
        if line.starts_with(prefix) {
            to.to_owned()
        } else {
            line.to_owned()
        }
    })
}

fn map_lines(contents: &str, mut map: impl FnMut(&str) -> String) -> String {
    contents
        .split_inclusive('\n')
        .map(|line| {
            let (text, ending) = line.strip_suffix('\n').map_or((line, ""), |text| (text, "\n"));
            map(text) + ending
        })
        .collect()
}

fn read(root: &Path, file: &str) -> laravel::Result<String> {
    std::fs::read_to_string(root.join(file)).with_context(|| format!("failed to read `{file}`"))
}

fn write(root: &Path, file: &str, contents: &str) -> laravel::Result<()> {
    std::fs::write(root.join(file), contents).with_context(|| format!("failed to write `{file}`"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> PathBuf {
        let root = std::env::temp_dir().join(format!("zeroxide-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"application\"\n\n[lib]\nname = \"app\"\n\n[dependencies]\nzeroxide = \"0.3\"\n",
        )
        .unwrap();
        std::fs::write(
            root.join("Cargo.lock"),
            "[[package]]\nname = \"application\"\n\n[[package]]\nname = \"zeroxide\"\n",
        )
        .unwrap();
        std::fs::write(root.join(".env.example"), "APP_NAME=Zeroxide\nAPP_ENV=local\n").unwrap();
        std::fs::write(
            root.join("README.md"),
            "# Zeroxide\n\n<!-- app:rename -->\nRun `app:rename acme`.\n<!-- /app:rename -->\n\nBuilt from the Zeroxide template.\n",
        )
        .unwrap();
        std::fs::write(root.join("docs/commands.md"), "Zeroxide runs `acme users:export`.\n").unwrap();

        root
    }

    #[test]
    fn it_renames_the_project() {
        let root = project();

        rename_project(&root, "application", "acme-cli").unwrap();

        let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
        assert!(read("Cargo.toml").contains("[package]\nname = \"acme-cli\"\n\n[lib]\nname = \"app\""));
        assert_eq!(
            read("Cargo.lock"),
            "[[package]]\nname = \"acme-cli\"\n\n[[package]]\nname = \"zeroxide\"\n"
        );
        assert_eq!(read(".env.example"), "APP_NAME=\"Acme Cli\"\nAPP_ENV=local\n");
        assert_eq!(read("README.md"), "# Acme Cli\n\nBuilt from the Zeroxide template.\n");
        assert_eq!(read("docs/commands.md"), "Acme Cli runs `acme-cli users:export`.\n");
        assert_eq!(project_root(&root.join("docs"), "acme-cli"), Some(root.clone()));
        assert_eq!(project_root(&root, "application"), None);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn it_refuses_names_cargo_or_the_project_cannot_use() {
        for name in ["", "1cli", "acme cli", "app", "zeroxide"] {
            assert!(validate(name).is_err(), "{name:?} should be refused");
        }
        assert!(validate("acme_cli-2").is_ok());
    }
}

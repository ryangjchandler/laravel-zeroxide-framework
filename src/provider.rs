use std::path::PathBuf;

use laravel::config::cache::StoreConfig;
use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::Package;
use crate::cache::{FileStore, user_cache_directory};
use crate::commands::{About, ListCommands};
use crate::rename::{Rename, TEMPLATE_NAME};

/// Sets up a Laravel Rust application to run as a console application.
///
/// - Running the binary without a command lists the commands instead of starting an HTTP server.
/// - The `file` cache store keeps values and locks as files. Debug builds keep them in
///   `storage/framework/cache`; release builds keep them in the user's cache directory, under
///   the package name.
/// - When `CACHE_STORE` isn't set, the default cache store is `file` rather than `memory`.
/// - `app:rename` renames a new application, while it still has the template's name.
/// - The `about` command shows the application's version, environment, and cache settings.
pub struct ZeroxideServiceProvider {
    package: crate::Package,
}

impl ZeroxideServiceProvider {
    #[must_use]
    pub const fn new(package: Package) -> Self {
        Self { package }
    }
}

impl ServiceProvider for ZeroxideServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        // A shipped binary runs from any directory, so it keeps its cache in the user's...
        let path = user_cache_directory().filter(|_| !cfg!(debug_assertions)).map_or_else(
            || config.app.storage_path("framework/cache"),
            |directory| directory.join(self.package.name),
        );
        config
            .cache
            .add_store("file", StoreConfig::custom("file").settings(path));

        // Laravel Rust falls back to `memory`, which forgets everything when the command exits...
        if env.get::<String>("CACHE_STORE").is_none() {
            config.cache.default = "file".into();
        }
    }

    fn register(&self, app: &mut Registrar) {
        app.instance(self.package);
        app.commands().add::<ListCommands>().add::<About>();

        // A new application keeps the template's name until it runs `app:rename` once...
        if cfg!(debug_assertions) && self.package.name == TEMPLATE_NAME {
            app.commands().add::<Rename>();
        }
        app.cache().extend("file", async |_, definition| {
            Ok(FileStore::new(definition.settings::<PathBuf>()?.clone()))
        });
    }
}

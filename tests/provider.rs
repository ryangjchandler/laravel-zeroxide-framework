use laravel::Application;
use laravel::config::Env;
use laravel::config::cache::StoreConfig;
use laravel::testing::MakesConsoleRequests as _;

fn app(env: &[(&str, &str)]) -> Application {
    zeroxide::configure(zeroxide::Package {
        name: "acme",
        version: "1.2.0",
    })
    .replace_env(Env::from_iter(env.iter().copied()))
    .create()
}

#[tokio::test]
async fn running_without_a_command_lists_the_commands() {
    app(&[])
        .command_args(Vec::<&str>::new())
        .await
        .assert_successful()
        .assert_output_contains("schedule:run")
        .assert_output_missing("serve");
}

#[tokio::test]
async fn the_file_store_is_the_default_when_cache_store_is_unset() {
    assert_eq!(app(&[]).config().cache.default, "file");
    assert_eq!(app(&[("CACHE_STORE", "")]).config().cache.default, "file");
}

#[tokio::test]
async fn an_explicit_cache_store_wins() {
    assert_eq!(app(&[("CACHE_STORE", "memory")]).config().cache.default, "memory");
}

#[tokio::test]
async fn the_application_can_replace_the_defaults() {
    let app = zeroxide::configure(zeroxide::Package {
        name: "acme",
        version: "1.2.0",
    })
    .replace_env(Env::default())
    .with_config(|config, _| config.cache.default = "memory".into())
    .create();

    assert_eq!(app.config().cache.default, "memory");
}

#[tokio::test]
async fn about_describes_the_application() {
    app(&[("APP_ENV", "staging"), ("CACHE_STORE", "memory")])
        .command("about")
        .await
        .assert_successful()
        .assert_output_contains("acme 1.2.0")
        .assert_output_contains(laravel::VERSION)
        .assert_output_contains("staging")
        .assert_output_contains("memory");
}

#[tokio::test]
async fn about_shows_where_the_application_moved_the_file_cache() {
    let path = std::env::temp_dir().join("zeroxide-moved-cache");
    let moved = path.clone();

    zeroxide::configure(zeroxide::Package {
        name: "acme",
        version: "1.2.0",
    })
    .replace_env(Env::default())
    .with_config(move |config, _| {
        config
            .cache
            .add_store("file", StoreConfig::custom("file").settings(moved));
    })
    .create()
    .command("about")
    .await
    .assert_successful()
    .assert_output_contains(&path.display().to_string());
}

#[tokio::test]
async fn app_rename_is_offered_only_before_the_application_is_renamed() {
    let new = zeroxide::configure(zeroxide::Package {
        name: "application",
        version: "0.1.0",
    })
    .replace_env(Env::default())
    .create();
    new.command("list").await.assert_output_contains("app:rename");

    app(&[]).command("list").await.assert_output_missing("app:rename");
}

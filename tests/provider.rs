use laravel::Application;
use laravel::config::Env;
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

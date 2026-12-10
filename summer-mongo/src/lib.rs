use mongodb::{bson::doc, options::ClientOptions, Client};
use schemars::JsonSchema;
use serde::Deserialize;
use std::time::Duration;
use summer::app::AppBuilder;
use summer::async_trait;
use summer::config::{ConfigRegistry, Configurable};
use summer::plugin::{MutableComponentRegistry, Plugin};

summer::submit_config_schema!("mongodb", MongoConfig);

#[derive(Debug, Clone, Deserialize, Configurable, JsonSchema)]
#[config_prefix = "mongodb"]
pub struct MongoConfig {
    /// Connection string, e.g. `mongodb://localhost:27017`. Driver options go in its query string.
    pub uri: String,
    /// Database registered as the `mongodb::Database` component.
    pub database: String,
    /// Name the client reports to the server, shown in its logs.
    #[serde(default)]
    pub app_name: Option<String>,
    /// Max connections in the pool (driver default: 10).
    #[serde(default)]
    pub max_pool_size: Option<u32>,
    /// Connections kept open even when idle (driver default: 0).
    #[serde(default)]
    pub min_pool_size: Option<u32>,
    /// Timeout for opening a connection, in milliseconds (driver default: 10000).
    #[serde(default)]
    pub connect_timeout_ms: Option<u64>,
    /// How long to wait for a usable server before failing, in milliseconds (driver default: 30000).
    #[serde(default)]
    pub server_selection_timeout_ms: Option<u64>,
}

pub struct MongoPlugin;

#[async_trait]
impl Plugin for MongoPlugin {
    async fn build(&self, app: &mut AppBuilder) {
        let config = app
            .get_config::<MongoConfig>()
            .expect("Failed to load [mongodb] configuration");

        let client = Self::connect(&config)
            .await
            .expect("Failed to create MongoDB client");
        let db = client.database(&config.database);

        // The driver connects lazily; ping so a bad URI or unreachable server fails at startup.
        db.run_command(doc! { "ping": 1 })
            .await
            .expect("Failed to reach MongoDB");

        // Client and Database are both cheap Arc-backed clones, so register both for injection.
        app.add_component(db);
        app.add_component(client.clone());
        app.add_shutdown_hook(move |_| {
            Box::new(async move {
                // immediate: don't hang shutdown on cursors or sessions still held somewhere.
                client.shutdown().immediate(true).await;
                Ok("MongoDB client shut down".to_string())
            })
        });
    }

    fn name(&self) -> &str {
        "MongoPlugin"
    }
}

impl MongoPlugin {
    async fn connect(config: &MongoConfig) -> mongodb::error::Result<Client> {
        let mut options = ClientOptions::parse(&config.uri).await?;
        if config.app_name.is_some() {
            options.app_name = config.app_name.clone();
        }
        // Only override when set, so options given in the URI still apply.
        if config.max_pool_size.is_some() {
            options.max_pool_size = config.max_pool_size;
        }
        if config.min_pool_size.is_some() {
            options.min_pool_size = config.min_pool_size;
        }
        if let Some(ms) = config.connect_timeout_ms {
            options.connect_timeout = Some(Duration::from_millis(ms));
        }
        if let Some(ms) = config.server_selection_timeout_ms {
            options.server_selection_timeout = Some(Duration::from_millis(ms));
        }
        Client::with_options(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mongodb::Database;
    use summer::plugin::ComponentRegistry;
    use summer::App;
    use testcontainers_modules::{mongo::Mongo, testcontainers::runners::AsyncRunner};

    // Needs Docker: starts a throwaway MongoDB container.
    #[tokio::test]
    async fn registers_working_client_and_database() {
        let mongo = Mongo::default().start().await.unwrap();
        let port = mongo.get_host_port_ipv4(27017).await.unwrap();
        let app = App::new()
            .use_config_str(&format!(
                "[mongodb]\nuri = \"mongodb://127.0.0.1:{port}\"\ndatabase = \"testdb\"\napp_name = \"t\"\nmax_pool_size = 5"
            ))
            .add_plugin(MongoPlugin)
            .build()
            .await
            .unwrap();
        assert!(app.get_component::<Client>().is_some());

        let db = app.get_expect_component::<Database>();
        assert_eq!(db.name(), "testdb");
        let coll = db.collection::<mongodb::bson::Document>("items");
        coll.insert_one(doc! { "name": "a" }).await.unwrap();
        let found = coll.find_one(doc! { "name": "a" }).await.unwrap();
        assert!(found.is_some());
    }

    #[tokio::test]
    #[should_panic(expected = "Failed to reach MongoDB")]
    async fn fails_at_startup_when_unreachable() {
        App::new()
            .use_config_str("[mongodb]\nuri = \"mongodb://127.0.0.1:1\"\ndatabase = \"testdb\"\nserver_selection_timeout_ms = 200")
            .add_plugin(MongoPlugin)
            .build()
            .await
            .unwrap();
    }
}

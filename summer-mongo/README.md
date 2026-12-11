# summer-mongo

[MongoDB](https://github.com/mongodb/mongo-rust-driver) plugin for [summer-rs](https://github.com/summer-rs/summer-rs).

It creates a `mongodb::Client` from your config, pings the server at startup (so a bad URI or unreachable server fails fast), and registers both the `Client` and the configured `mongodb::Database` as components. The client is shut down when the app stops.

## Install

```toml
[dependencies]
summer-mongo = "0.7"
# optional: driver command/connection logs through summer's tracing setup
# summer-mongo = { version = "0.7", features = ["tracing"] }
```

## Configuration

`config/app.toml`:

```toml
[mongodb]
uri = "mongodb://localhost:27017"   # required; driver options may go in the query string
database = "mydb"                   # required; registered as the `Database` component

# optional
app_name = "my-app"
max_pool_size = 20                  # driver default: 10
min_pool_size = 2                   # driver default: 0
connect_timeout_ms = 5000           # driver default: 10000
server_selection_timeout_ms = 5000  # driver default: 30000; also bounds the startup ping
```

Fields left out keep whatever the URI sets, then the driver default. The config schema is registered, so editors with summer-rs support autocomplete these keys.

## Usage

### Register the plugin

```rust
use summer::{App, auto_config};
use summer_mongo::MongoPlugin;
use summer_web::{WebConfigurator, WebPlugin};

#[auto_config(WebConfigurator)]
#[tokio::main]
async fn main() {
    App::new()
        .add_plugin(MongoPlugin)
        .add_plugin(WebPlugin)
        .run()
        .await
}
```

### Use the database in a handler

```rust
use anyhow::Context;
use mongodb::{Database, bson::doc};
use serde::{Deserialize, Serialize};
use summer_web::{axum::Json, error::Result, extractor::{Component, Path}, get};

#[derive(Serialize, Deserialize)]
struct User {
    name: String,
    email: String,
}

#[get("/users/{name}")]
async fn get_user(
    Component(db): Component<Database>,
    Path(name): Path<String>,
) -> Result<Json<Option<User>>> {
    let user = db
        .collection::<User>("users")
        .find_one(doc! { "name": name })
        .await
        .context("find user failed")?;
    Ok(Json(user))
}
```

### Inject into a service

```rust
use mongodb::{Collection, Database, bson::doc};
use summer::plugin::service::Service;

#[derive(Clone, Service)]
struct UserService {
    #[inject(component)]
    db: Database,
}

impl UserService {
    fn users(&self) -> Collection<User> {
        self.db.collection("users")
    }

    async fn create(&self, user: User) -> mongodb::error::Result<()> {
        self.users().insert_one(user).await?;
        Ok(())
    }
}
```

Need another database on the same server? Inject `mongodb::Client` and call `client.database("other")`.

## Tests

```sh
cargo test
```

The integration test starts a throwaway MongoDB container via [testcontainers](https://github.com/testcontainers/testcontainers-rs), so Docker must be running.

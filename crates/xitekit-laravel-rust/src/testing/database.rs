//! One database per test, on the engine the test matrix names (`docs/ci.md`).

use std::path::Path;

use laravel::Application;
use laravel::db;
use laravel::foundation::ApplicationBuilder;

/// The environment variable that names the server of the test matrix: a `postgres://` or
/// `mysql://` URL whose user may create databases. Unset or empty: SQLite.
pub const TEST_DATABASE_URL: &str = "XK_TEST_DATABASE_URL";

/// The database engine a test runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TestEngine {
    /// A SQLite file in the test's directory.
    Sqlite,
    /// A fresh database on the PostgreSQL server of [`TEST_DATABASE_URL`].
    Postgres,
    /// A fresh database on the MySQL server of [`TEST_DATABASE_URL`].
    Mysql,
}

impl TestEngine {
    /// The engine [`TEST_DATABASE_URL`] names, for expectations that differ by engine (NULL
    /// order, case folding outside ASCII; `docs/ci.md`).
    #[must_use]
    pub fn current() -> Self {
        let server = std::env::var(TEST_DATABASE_URL).unwrap_or_default();
        if server.is_empty() {
            return Self::Sqlite;
        }
        engine_of(&server)
            .unwrap_or_else(|| panic!("{TEST_DATABASE_URL}: only postgres:// and mysql:// servers"))
    }
}

fn engine_of(url: &str) -> Option<TestEngine> {
    if url.starts_with("postgres://") || url.starts_with("postgresql://") {
        Some(TestEngine::Postgres)
    } else if url.starts_with("mysql://") {
        Some(TestEngine::Mysql)
    } else {
        None
    }
}

/// A database of its own for one test: a SQLite file by default, or a new, empty database on the
/// server of [`TEST_DATABASE_URL`] (`xk_t_` and a random suffix; left behind when the test
/// ends, so run the matrix on a throwaway server). A PostgreSQL server needs a UTF-8 template
/// database (the collation requirements of `docs/ci.md`). The application enables the laravel-rust
/// driver of that engine (`database-postgres` / `database-mysql`).
///
/// ```no_run
/// use laravel::Application;
/// use xitekit_laravel_rust::testing::TestDatabase;
///
/// # async fn test(directory: &std::path::Path) {
/// let database = TestDatabase::create(directory).await;
/// let app = database
///     .configure(Application::configure().for_testing(directory))
///     .create();
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct TestDatabase {
    engine: TestEngine,
    url: String,
}

impl TestDatabase {
    /// A new database for one test; SQLite files go into `directory`.
    ///
    /// # Panics
    ///
    /// When [`TEST_DATABASE_URL`] names another scheme, or the database cannot be created.
    pub async fn create(directory: &Path) -> Self {
        let server = std::env::var(TEST_DATABASE_URL).unwrap_or_default();
        if server.is_empty() {
            return Self {
                engine: TestEngine::Sqlite,
                url: format!(
                    "sqlite://{}?mode=rwc",
                    directory.join("test.sqlite").display()
                ),
            };
        }
        let engine = TestEngine::current();
        let name = format!("xk_t_{}", laravel::str::random(16).to_ascii_lowercase());
        let admin = Application::configure()
            .for_testing(directory)
            .with_envs([("APP_DEBUG", "false")])
            .with_env("DB_CONNECTION", connection(engine))
            .with_env("DATABASE_URL", &server)
            .create();
        // The name is `xk_t_` and 16 of `[a-z0-9]`; MySQL gets the collation the matrix needs
        // whatever the server's default (`docs/ci.md`).
        let statement = match engine {
            TestEngine::Mysql => {
                format!("CREATE DATABASE {name} CHARACTER SET utf8mb4 COLLATE utf8mb4_0900_ai_ci")
            }
            _ => format!("CREATE DATABASE {name}"),
        };
        admin
            .scope(async || {
                db::default_connection()?
                    .query(db::sqlx::AssertSqlSafe(statement))
                    .unprepared()
                    .await
                    .map(|_| ())
            })
            .await
            .unwrap_or_else(|error| panic!("{TEST_DATABASE_URL}: {error}"));
        Self {
            engine,
            url: with_database(&server, &name),
        }
    }

    /// The engine.
    #[must_use]
    pub fn engine(&self) -> TestEngine {
        self.engine
    }

    /// The connection URL (`DATABASE_URL`).
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// `builder` connected to this database (`DB_CONNECTION`, `DATABASE_URL`).
    pub fn configure(&self, builder: ApplicationBuilder) -> ApplicationBuilder {
        builder
            .with_env("DB_CONNECTION", connection(self.engine))
            .with_env("DATABASE_URL", &self.url)
    }
}

fn connection(engine: TestEngine) -> &'static str {
    match engine {
        TestEngine::Sqlite => "sqlite",
        TestEngine::Postgres => "postgres",
        TestEngine::Mysql => "mysql",
    }
}

/// `server` with its database path replaced by `name`, the query kept.
fn with_database(server: &str, name: &str) -> String {
    let (base, query) = server.split_once('?').map_or((server, ""), |(b, q)| (b, q));
    let authority_start = base.find("://").map_or(0, |at| at + 3);
    let path_start = base[authority_start..]
        .find('/')
        .map_or(base.len(), |at| authority_start + at);
    let mut url = format!("{}/{name}", &base[..path_start]);
    if !query.is_empty() {
        url.push('?');
        url.push_str(query);
    }
    url
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_database_name_replaces_the_path() {
        assert_eq!(
            super::with_database("postgres://xk:xk@127.0.0.1:5432/postgres", "xk_t_a"),
            "postgres://xk:xk@127.0.0.1:5432/xk_t_a"
        );
        assert_eq!(
            super::with_database("mysql://xk:xk@127.0.0.1?ssl-mode=disabled", "xk_t_a"),
            "mysql://xk:xk@127.0.0.1/xk_t_a?ssl-mode=disabled"
        );
    }
}

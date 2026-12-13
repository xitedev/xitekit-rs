//! The demo's MCP server (D243) and the profile's MCP tokens (D242): two synthetic tools over
//! the demo items, the admin's cap `full` (they manage items), everyone else's `write`.

use std::collections::HashSet;

use laravel::auth::{Auth, UserProvider};
use laravel::http::{IntoResponse, Response};
use laravel::prelude::*;
use serde_json::json;
use xitekit_core::Page;
use xitekit_laravel_rust::mcp::xitekit_mcp::Registry;
use xitekit_laravel_rust::mcp::{
    McpApp, McpInfo, McpMaxLevel, McpServer, Mode, NoArgs, Principal, Tool, ToolError, tokens,
};
use xitekit_laravel_rust::render;

use crate::two_factor::Flows;
use crate::users::{DemoUsers, User};

pub const SETTINGS_PAGE: &str = "/profile/mcp";
/// The permission behind the item tools (the admin's).
const ITEMS: &str = "admin.items.manage";

pub type Server = McpServer<DemoMcp>;

/// What a demo tool runs with: the actor.
#[derive(Clone)]
pub struct Ctx {
    pub user: User,
}

pub struct DemoMcp {
    registry: Registry<Ctx>,
}

impl Default for DemoMcp {
    fn default() -> Self {
        let registry = Registry::new([
            Tool::whoami(
                "whoami",
                "Who you are and what you may do.",
                |ctx: Ctx| async move {
                    Ok::<_, ToolError>(json!({ "id": ctx.user.id, "name": ctx.user.name }))
                },
            ),
            Tool::read(
                "items_list",
                ITEMS,
                "Lists the demo items.",
                |_: Ctx, _: NoArgs| async {
                    Ok::<_, ToolError>(json!({ "items": [{ "id": 1, "name": "Synthetic item" }] }))
                },
            ),
            Tool::write(
                "items_touch",
                ITEMS,
                "Marks the demo items as checked (changes nothing in the demo).",
                |_: Ctx, _: NoArgs, mode: Mode| async move {
                    Ok::<_, ToolError>(json!({ "applied": mode == Mode::Apply }))
                },
            ),
        ])
        .expect("the demo tools are valid");
        Self { registry }
    }
}

impl McpApp for DemoMcp {
    type User = User;
    type Ctx = Ctx;
    const USER_TYPE: &'static str = "user";

    fn registry(&self) -> &Registry<Ctx> {
        &self.registry
    }

    fn info(&self) -> McpInfo {
        McpInfo::new("xitekit-demo", env!("CARGO_PKG_VERSION"))
            .instructions("A synthetic demo. Start with whoami.")
    }

    async fn user(&self, id: &str) -> laravel::Result<Option<User>> {
        let Ok(id) = id.parse::<i64>() else {
            return Ok(None);
        };
        laravel::container::resolve::<DemoUsers>()
            .await?
            .find(&id)
            .await
    }

    async fn max_level(&self, user: &User) -> laravel::Result<McpMaxLevel> {
        Ok(if user.permissions.iter().any(|held| held == ITEMS) {
            McpMaxLevel::Full
        } else {
            McpMaxLevel::Write
        })
    }

    async fn permissions(&self, user: &User) -> laravel::Result<HashSet<String>> {
        Ok(user.permissions.iter().cloned().collect())
    }

    fn context(&self, user: &User, _principal: &Principal, _request_id: &str) -> Ctx {
        Ctx { user: user.clone() }
    }

    fn mcp_url(&self) -> String {
        std::env::var("DEMO_MCP_URL").unwrap_or_else(|_| "https://demo.example.test/mcp".to_owned())
    }

    fn impersonated(&self, _request: &Request) -> bool {
        // The demo has no impersonation.
        false
    }
}

pub fn server() -> Server {
    McpServer::new(DemoMcp::default())
}

async fn current() -> laravel::Result<laravel::container::Inject<Server>> {
    laravel::container::resolve::<Server>().await
}

async fn enabled() -> laravel::Result<bool> {
    Ok(crate::DemoOptions::current().await?.mcp)
}

/// Ends every MCP token of `user` (a password change or reset, D243 item 8).
pub async fn revoke_all(user: &User) -> laravel::Result<()> {
    if !enabled().await? {
        return Ok(());
    }
    if let Some(owner) = tokens::Owner::of(DemoMcp::USER_TYPE, user) {
        tokens::revoke_all(&owner).await?;
    }
    Ok(())
}

/// `POST /mcp`, and `GET`/`DELETE`, which a stateless server answers `405`.
async fn endpoint(request: Request) -> laravel::Result<Response> {
    if !enabled().await? {
        return Err(xitekit_laravel_rust::not_found());
    }
    current().await?.handle(request).await
}

async fn health() -> laravel::Result<Response> {
    if !enabled().await? {
        return Err(xitekit_laravel_rust::not_found());
    }
    Ok(Server::health().into_response())
}

/// The MCP routes, outside the `web` group.
pub fn routes(route: &mut laravel::routing::Router) {
    route.post("/mcp", endpoint);
    route.get("/mcp", endpoint);
    route.delete("/mcp", endpoint);
    route.get("/mcp/health", health);
}

/// `GET /profile/mcp`.
pub async fn show_settings(
    Authenticated(user): Authenticated<User>,
    request: Request,
) -> laravel::Result<Response> {
    if !enabled().await? {
        return Err(xitekit_laravel_rust::not_found());
    }
    let flows = laravel::container::resolve::<Flows>().await?;
    match current()
        .await?
        .profile_form(&request, &flows, &user)
        .await?
    {
        Some(form) => Ok(render(Page::form(form)).into_response()),
        None => Err(xitekit_laravel_rust::forbidden()),
    }
}

/// `POST /_xk/profile/mcp/tokens`.
pub async fn create(auth: Auth<User>, mut request: Request) -> laravel::Result<Response> {
    action(auth, &mut request, "tokens").await
}

/// `POST /_xk/profile/mcp/tokens/{id}/{action}` (`level`, `revoke`).
pub async fn token_action(
    Params((id, action_name)): Params<(String, String)>,
    auth: Auth<User>,
    mut request: Request,
) -> laravel::Result<Response> {
    action(auth, &mut request, &format!("tokens/{id}/{action_name}")).await
}

async fn action(auth: Auth<User>, request: &mut Request, path: &str) -> laravel::Result<Response> {
    if !enabled().await? {
        return Err(xitekit_laravel_rust::not_found());
    }
    let flows = laravel::container::resolve::<Flows>().await?;
    current()
        .await?
        .profile_action(request, &auth, &flows, path)
        .await
}

//! Console commands of the MCP authorization server (brief §5.3, §5.5): pre-registered clients
//! for agents that support neither client ID metadata documents nor registration, and pruning.
//! Register them with [`register`] in the application's `with_commands`, and schedule
//! `mcp:prune` hourly.

use laravel::console::{Commands, Console, clap};

use super::{clients, tokens};

/// Adds `mcp:client:create`, `mcp:client:disable` and `mcp:prune` to `commands`.
pub fn register(commands: &mut Commands) {
    commands
        .add::<CreateClient>()
        .add::<DisableClient>()
        .add::<Prune>();
}

/// Register an MCP OAuth client by hand (an agent without client metadata documents). A
/// confidential client's secret is printed once.
#[derive(Debug, clap::Parser)]
#[command(name = "mcp:client:create")]
pub struct CreateClient {
    /// The client's name, shown on the consent page.
    name: String,
    /// An exact redirect URI (repeat for several): `https` on a public host, or loopback `http`.
    /// An `https` host must also be on the application's redirect-host list, when it has one.
    #[arg(long = "redirect-uri", required = true)]
    redirect_uris: Vec<String>,
    /// A confidential client, which authenticates with a secret.
    #[arg(long)]
    confidential: bool,
}

#[laravel::console::command]
impl CreateClient {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        match clients::register(&self.name, &self.redirect_uris, self.confidential).await? {
            Ok(registered) => {
                tracing::info!(target: "xitekit::mcp", client = %registered.client.client_id, "MCP client registered from the console");
                console.success(format!(
                    "Client `{}` registered.",
                    registered.client.client_id
                ));
                console.line(format!("client_id: {}", registered.client.client_id));
                if let Some(secret) = registered.secret {
                    console.warn("The secret is shown once: store it now.");
                    console.line(format!("client_secret: {secret}"));
                }
                Ok(0)
            }
            Err(clients::Refused::BadName) => {
                console.error("Name the client in 1 to 100 characters.");
                Ok(1)
            }
            Err(_) => {
                console.error(format!(
                    "Give 1 to {} redirect URIs: https on a public host name with the default \
                     port, or http on a loopback address; no fragment, userinfo or wildcard.",
                    clients::MAX_REDIRECT_URIS
                ));
                Ok(1)
            }
        }
    }
}

/// Disable an MCP OAuth client: its tokens stop working at once.
#[derive(Debug, clap::Parser)]
#[command(name = "mcp:client:disable")]
pub struct DisableClient {
    /// The client id.
    client_id: String,
}

#[laravel::console::command]
impl DisableClient {
    async fn handle(self, console: &mut Console) -> laravel::Result<u8> {
        if clients::disable(&self.client_id).await? {
            tracing::info!(target: "xitekit::mcp", client = %self.client_id, "MCP client disabled from the console");
            console.success("Client disabled.");
            Ok(0)
        } else {
            console.error("No such enabled client.");
            Ok(1)
        }
    }
}

/// Delete MCP tokens, codes, requests, grants and clients no request can reach any more.
#[derive(Debug, clap::Parser)]
#[command(name = "mcp:prune")]
pub struct Prune {}

#[laravel::console::command]
impl Prune {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let deleted = tokens::prune().await?;
        console.info(format!("{deleted} MCP rows pruned."));
        Ok(())
    }
}

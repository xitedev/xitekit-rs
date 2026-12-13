//! The tools of an application and the decision for a call (D243 items 2 and 9): the tools a
//! call reaches are those whose permission the actor holds now, at or below the token's level
//! capped by the actor's cap.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::error::ToolError;
use crate::level::{McpLevel, McpMaxLevel};
use crate::tool::{Guards, Principal, Ran, Tool, ToolKind};

/// Who calls and what they hold now: the principal, the token's level, the actor's cap and
/// permissions, and the guards of the application.
pub struct Caller<'a> {
    /// The grant or personal token, and the actor.
    pub principal: &'a Principal,
    /// The level the token carries.
    pub token: McpLevel,
    /// The actor's cap now (D243 item 2).
    pub cap: McpMaxLevel,
    /// Whether the actor holds a permission now.
    pub permitted: &'a (dyn Fn(&str) -> bool + Sync),
    /// Storage, encryption and the clock.
    pub guards: &'a dyn Guards,
}

impl std::fmt::Debug for Caller<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Caller")
            .field("principal", self.principal)
            .field("token", &self.token)
            .field("cap", &self.cap)
            .finish_non_exhaustive()
    }
}

impl Caller<'_> {
    /// Whether a tool needing `level` is within the actor's cap: above it a tool narrows away
    /// silently, since no consent could grant more.
    fn within_cap(&self, level: McpLevel) -> bool {
        self.cap.level().is_some_and(|cap| level <= cap)
    }

    fn reaches<C>(&self, tool: &Tool<C>) -> bool {
        tool.permission().is_none_or(self.permitted) && self.within_cap(tool.kind().level())
    }
}

/// What a call of a tool by name may do.
#[non_exhaustive]
pub enum Decision<'a, C> {
    /// Run it.
    Run(&'a Tool<C>),
    /// The actor holds the permission and the cap, but the token's level is too low: answer
    /// `403` with `insufficient_scope` and the scope of this level, so the agent can ask for
    /// more.
    StepUp(McpLevel),
    /// No such tool, one the actor's permissions leave out, or one above the actor's cap: one
    /// answer for all, so a token cannot probe for tools it does not reach.
    Unknown,
}

impl<C> std::fmt::Debug for Decision<'_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Run(tool) => write!(f, "Run({})", tool.name()),
            Self::StepUp(level) => write!(f, "StepUp({level})"),
            Self::Unknown => f.write_str("Unknown"),
        }
    }
}

/// Why [`Registry::call`] did not answer.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Refusal {
    /// Answer `403 insufficient_scope` for this level's scope.
    StepUp(McpLevel),
    /// The tool's or a guard's error; an unknown tool is [`ToolError::unknown_tool`].
    Error(ToolError),
}

impl From<ToolError> for Refusal {
    fn from(error: ToolError) -> Self {
        Self::Error(error)
    }
}

/// The tools of an application, by name.
pub struct Registry<C> {
    tools: BTreeMap<&'static str, Tool<C>>,
}

impl<C> std::fmt::Debug for Registry<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.tools.keys()).finish()
    }
}

/// A registry that cannot be built.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RegistryError {
    /// Two tools share a name.
    Duplicate(&'static str),
    /// A name outside `^[a-z][a-z0-9_]{0,63}$`.
    BadName(&'static str),
    /// A tool's own argument is named like a guard argument (`dry_run`, `reason`, ...).
    ReservedArgument(&'static str, String),
    /// An account-security tool the application did not allow by name.
    AccountSecurity(&'static str),
    /// An allowed account-security tool that is not two-step (full level and a dry run).
    AccountSecurityKind(&'static str),
    /// A name allowed as account security that names no account-security tool.
    NotAccountSecurity(String),
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Duplicate(name) => write!(f, "two MCP tools are named `{name}`"),
            Self::BadName(name) => write!(f, "MCP tool name `{name}` is not snake_case"),
            Self::ReservedArgument(name, argument) => {
                write!(
                    f,
                    "MCP tool `{name}` has its own argument `{argument}`, a guard's name"
                )
            }
            Self::AccountSecurity(name) => write!(
                f,
                "MCP tool `{name}` is account security and the application did not allow it (D243 item 9)"
            ),
            Self::NotAccountSecurity(name) => write!(
                f,
                "`{name}` is allowed as account security but no account-security tool has that name"
            ),
            Self::AccountSecurityKind(name) => write!(
                f,
                "account-security MCP tool `{name}` must be two-step (D243 item 9)"
            ),
        }
    }
}

impl std::error::Error for RegistryError {}

impl<C> Registry<C> {
    /// The registry of `tools`; an account-security tool is refused.
    ///
    /// # Errors
    ///
    /// See [`RegistryError`].
    pub fn new(tools: impl IntoIterator<Item = Tool<C>>) -> Result<Self, RegistryError> {
        Self::allowing(tools, &[])
    }

    /// The registry of `tools`, taking the account-security tools named in `allowed` (D243
    /// item 9: the application opts in per tool, and each is two-step).
    ///
    /// # Errors
    ///
    /// See [`RegistryError`].
    pub fn allowing(
        tools: impl IntoIterator<Item = Tool<C>>,
        allowed: &[&str],
    ) -> Result<Self, RegistryError> {
        let mut map = BTreeMap::new();
        for tool in tools {
            let name = tool.name();
            if !is_name(name) {
                return Err(RegistryError::BadName(name));
            }
            if let Some(argument) = tool.clashes().first() {
                return Err(RegistryError::ReservedArgument(name, argument.clone()));
            }
            if tool.is_account_security() {
                if !allowed.contains(&name) {
                    return Err(RegistryError::AccountSecurity(name));
                }
                if tool.kind() != ToolKind::TwoStep {
                    return Err(RegistryError::AccountSecurityKind(name));
                }
            }
            if map.insert(name, tool).is_some() {
                return Err(RegistryError::Duplicate(name));
            }
        }
        if let Some(name) = allowed.iter().find(|name| {
            !map.get(**name)
                .is_some_and(|tool: &Tool<C>| tool.is_account_security())
        }) {
            return Err(RegistryError::NotAccountSecurity((*name).to_owned()));
        }
        Ok(Self { tools: map })
    }

    /// Every tool, by name.
    pub fn all(&self) -> impl Iterator<Item = &Tool<C>> {
        self.tools.values()
    }

    /// The tools `caller` lists, by name: permitted, within the cap and the token's level.
    pub fn listed<'a>(&'a self, caller: &'a Caller<'a>) -> impl Iterator<Item = &'a Tool<C>> + 'a {
        self.tools
            .values()
            .filter(move |tool| caller.reaches(tool) && tool.kind().level() <= caller.token)
    }

    /// The decision for a call of `name` by `caller`.
    pub fn decide(&self, caller: &Caller<'_>, name: &str) -> Decision<'_, C> {
        let Some(tool) = self.tools.get(name) else {
            return Decision::Unknown;
        };
        if !caller.reaches(tool) {
            return Decision::Unknown;
        }
        let needs = tool.kind().level();
        if needs > caller.token {
            return Decision::StepUp(needs);
        }
        Decision::Run(tool)
    }
}

impl<C: Clone + Send + 'static> Registry<C> {
    /// Decides and calls `name` for `caller` with the application's context.
    ///
    /// # Errors
    ///
    /// [`Refusal::StepUp`], or the tool's or a guard's error.
    pub async fn call(
        &self,
        caller: &Caller<'_>,
        name: &str,
        ctx: C,
        args: Value,
    ) -> Result<Ran, Refusal> {
        match self.decide(caller, name) {
            Decision::Run(tool) => Ok(tool
                .call(ctx, caller.principal, caller.guards, args)
                .await?),
            Decision::StepUp(level) => Err(Refusal::StepUp(level)),
            Decision::Unknown => Err(Refusal::Error(ToolError::unknown_tool())),
        }
    }
}

fn is_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

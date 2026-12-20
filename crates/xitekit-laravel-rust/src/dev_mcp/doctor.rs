//! `doctor` (D248 item 7): fixed text per code, with only route, element and setting names put
//! in, never a value, an exception or SQL.

use laravel::Application;
use laravel::cookie::SameSite;
use serde_json::{Value, json};
use xitekit_core::{Element, ElementKind};

use super::DevMcpApp;
use super::docs::DocsIndex;
use super::run::{self, Refused};
use super::server::pages;

/// The renderer package beside the application.
pub(crate) struct Renderer {
    /// The spec version it was built for (`package.json` `xitekit.spec`).
    pub spec: Option<String>,
    /// Its `docs.json`.
    pub docs: Option<DocsIndex>,
}

/// The renderer's npm package, under `node_modules` of the directory the command runs in.
pub(crate) const RENDERER_PACKAGE: &str = "node_modules/@xitedev/xitekit";
const MAX_DOCS_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) fn renderer(_application: &Application) -> Option<Renderer> {
    let root = std::env::current_dir().ok()?.join(RENDERER_PACKAGE);
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(root.join("package.json")).ok()?).ok()?;
    let spec = manifest
        .pointer("/xitekit/spec")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let docs_path = root.join("docs.json");
    let docs = std::fs::metadata(&docs_path)
        .ok()
        .filter(|meta| meta.is_file() && meta.len() <= MAX_DOCS_BYTES)
        .and_then(|_| std::fs::read(&docs_path).ok())
        .and_then(|bytes| serde_json::from_slice::<DocsIndex>(&bytes).ok())
        .filter(|index| {
            index.source == "renderer"
                && index
                    .pages
                    .iter()
                    .all(|page| page.page.starts_with("renderer/"))
        });
    Some(Renderer { spec, docs })
}

struct Finding {
    code: &'static str,
    severity: &'static str,
    route: Option<String>,
    element: Option<String>,
    message: String,
    fix: &'static str,
}

impl Finding {
    fn json(&self, actor: Option<&Value>) -> Value {
        let mut out = json!({
            "code": self.code,
            "severity": self.severity,
            "message": self.message,
            "fix": self.fix,
        });
        if let Some(route) = &self.route {
            out["route"] = json!(route.chars().take(2048).collect::<String>());
        }
        if let Some(element) = &self.element {
            out["element"] = json!(element.chars().take(500).collect::<String>());
        }
        if let Some(actor) = actor {
            out["actor"] = actor.clone();
        }
        out
    }
}

fn config_findings(out: &mut Vec<Finding>) {
    let session = &laravel::config().session;
    if !session.encrypt
        || session.secure != Some(true)
        || !session.http_only
        || session.same_site == SameSite::None
    {
        out.push(Finding {
            code: "config.session-cookie",
            severity: "warning",
            route: None,
            element: None,
            message: "The session is not encrypted, or its cookie is not Secure, HttpOnly and SameSite \
                      Lax or Strict (SESSION_ENCRYPT, SESSION_SECURE_COOKIE, SESSION_HTTP_ONLY, SESSION_SAME_SITE)."
                .to_owned(),
            fix: "Set SESSION_ENCRYPT=true and SESSION_SECURE_COOKIE=true in production, keep HttpOnly, and use SameSite lax or strict.",
        });
    }
}

fn element_findings(out: &mut Vec<Finding>, route: &str, elements: &[Element]) {
    for element in elements.iter().filter(|element| element.ability.is_none()) {
        let (code, message, fix) = match element.kind {
            ElementKind::Command => (
                "command.no-ability",
                "A command on this page checks no ability.",
                "Gate the command with `.can(..)`, or check the ability in its handler and say so in a comment.",
            ),
            ElementKind::Export => (
                "export.open-to-viewers",
                "The export is open to every viewer of the table.",
                "Gate the export with `.can(..)` unless every viewer of the table may download every row.",
            ),
            _ => continue,
        };
        out.push(Finding {
            code,
            severity: "warning",
            route: Some(route.to_owned()),
            element: Some(element.path.clone()),
            message: message.to_owned(),
            fix,
        });
    }
}

/// The report for `route` (a listed template) or every listed page; the `page.*` codes and the
/// declarations only with `user`, for pages whose template has no parameters.
pub(crate) async fn report(
    app: &dyn DevMcpApp,
    application: &Application,
    route: Option<&str>,
    user: Option<&str>,
    actor: Option<Value>,
) -> Result<Value, String> {
    let mut out = Vec::new();
    match renderer(application) {
        None => out.push(Finding {
            code: "renderer.missing",
            severity: "warning",
            route: None,
            element: None,
            message: format!("No renderer package at {RENDERER_PACKAGE} to compare the spec version with."),
            fix: "Install @xitedev/xitekit beside the application, or ignore this outside a full-stack checkout.",
        }),
        Some(renderer) if renderer.spec.as_deref() != Some(xitekit_core::SPEC_VERSION) => out.push(Finding {
            code: "spec.version-mismatch",
            severity: "error",
            route: None,
            element: None,
            message: format!(
                "The renderer is built for another spec version than this backend ({}).",
                xitekit_core::SPEC_VERSION
            ),
            fix: "Install the @xitedev/xitekit version that docs/compatibility.md lists for this backend.",
        }),
        Some(_) => {}
    }
    config_findings(&mut out);
    let listed = pages(app, application);
    if route.is_some_and(|route| !listed.iter().any(|page| page.route == route)) {
        return Err("No listed page has this route.".to_owned());
    }
    if let Some(user) = user {
        for page in listed
            .iter()
            .filter(|page| route.is_none_or(|route| page.route == route))
        {
            if page.route.contains('{') {
                continue;
            }
            match run::run(app, application, &page.route, user).await {
                // A refusal stops the page checks; the agent must not read the rest as clean.
                Err(Refused::TooLarge) => {}
                Err(refused) => return Err(super::server::refusal(refused)),
                Ok(ran) if ran.status >= 500 => out.push(Finding {
                    code: "page.failed",
                    severity: "error",
                    route: Some(page.route.clone()),
                    element: None,
                    message: "The page's handler failed for this user.".to_owned(),
                    fix: "Open the page as this user with the application's log open, and fix the error it reports.",
                }),
                Ok(ran) if ran.status == 200 && ran.schema.is_none() && page.kind != super::PageKind::Custom => out.push(Finding {
                    code: "page.invalid",
                    severity: "error",
                    route: Some(page.route.clone()),
                    element: None,
                    message: "The page answered for this user does not read as a Xitekit page.".to_owned(),
                    fix: "Render the page with xitekit_laravel_rust::render, or list it with PageKind::Custom.",
                }),
                Ok(ran) => {
                    if ran.status == 200 && !ran.csp_strict {
                        out.push(Finding {
                            code: "config.csp",
                            severity: "warning",
                            route: Some(page.route.clone()),
                            element: None,
                            message: "The page is served without a strict Content-Security-Policy (D133).".to_owned(),
                            fix: "Add xitekit_laravel_rust::SecurityHeaders to the web middleware and keep its default policy.",
                        });
                    }
                    element_findings(&mut out, &page.route, ran.elements.as_deref().unwrap_or_default());
                }
            }
        }
    }
    let findings: Vec<Value> = out
        .iter()
        .take(1000)
        .map(|finding| finding.json(actor.as_ref()))
        .collect();
    Ok(json!({ "findings": findings }))
}

//! The texts xitekit shows, in the request's language through laravel-rust's translations
//! (XIT-580): [`XitekitServiceProvider`] registers this crate's `lang/*.json` and installs the
//! [`xitekit_core::lang`] translator.

use laravel::container::Registrar;
use laravel::context::Context;
use laravel::foundation::ServiceProvider;
use laravel::lang;
use xitekit_core::lang::Template;

/// Registers xitekit's translations (`lang/uk.json`, keyed by the English text) and translates
/// the texts xitekit itself shows (validation messages, refusals, error page texts) into the
/// request's language. The application's own `lang/<locale>.json` lines win over these.
///
/// ```no_run
/// use laravel::Application;
///
/// Application::configure()
///     .with_providers(|providers| {
///         providers.add(xitekit_laravel_rust::XitekitServiceProvider);
///     });
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct XitekitServiceProvider;

impl ServiceProvider for XitekitServiceProvider {
    fn register(&self, app: &mut Registrar) {
        app.translations(laravel::embed!("lang"));
        xitekit_core::lang::set_translator(translate);
    }
}

/// The translator of [`XitekitServiceProvider`]: `None` outside the application (a plain test,
/// a task spawned with `tokio::spawn`), where `lang::get!` would panic.
fn translate(template: Template<'_>) -> Option<String> {
    Context::current()?;
    Some(match template {
        Template::Text(text) => lang::get!(text),
        Template::Plural {
            count,
            singular,
            plural,
        } => lang::choice!(count, singular, plural),
    })
}

/// `text` (a text without placeholders) in the current language.
pub(crate) fn tr(text: &str) -> String {
    xitekit_core::lang::text(text, &[])
}

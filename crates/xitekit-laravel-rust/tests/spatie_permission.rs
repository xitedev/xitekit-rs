//! `spatie::permission::PermissionSet` against spatie-laravel-permission with teams, on SQLite.

use laravel::Application;
use laravel::testing::MakesConsoleRequests;
use spatie_permission::{PermissionConfig, Registrar, Subject, TeamRole};
use tempfile::TempDir;
use xitekit_core::{Menu, MenuItem, Permissions};
use xitekit_laravel_rust::spatie::permission::PermissionSet;

laravel::db::migrations!(fn migrations = "tests/spatie_migrations");

const GUARD: &str = "web";
const USER: &str = "App\\Models\\User";

fn config(wildcards: bool) -> PermissionConfig {
    PermissionConfig {
        teams: true,
        enable_wildcard_permission: wildcards,
        ..PermissionConfig::default()
    }
}

async fn run<F, Fut>(config: PermissionConfig, body: F)
where
    F: FnOnce(Registrar<TeamRole>) -> Fut,
    Fut: Future<Output = laravel::Result<()>>,
{
    let directory = TempDir::new().unwrap();
    let url = format!(
        "sqlite://{}?mode=rwc",
        directory.path().join("app.sqlite").display()
    );
    let section = config.clone();
    let app = Application::configure()
        .for_testing(directory.path())
        .with_env("DB_CONNECTION", "sqlite")
        .with_env("DATABASE_URL", url)
        .with_config(move |sections, _| {
            sections.set(section.clone());
        })
        .with_migrations(migrations())
        .create();
    app.command("migrate --no-interaction")
        .await
        .assert_successful();
    app.scope(async || body(Registrar::<TeamRole>::new(config)?).await)
        .await
        .unwrap();
}

fn user(id: i64) -> Subject {
    Subject::new(USER, id, GUARD)
}

#[laravel::test]
async fn holds_direct_and_role_permissions_of_the_current_team_only() {
    run(config(false), async |registrar| {
        registrar.create_permission("items.view", GUARD).await?;
        registrar.create_permission("items.manage", GUARD).await?;
        registrar.create_permission("tenants.manage", GUARD).await?;
        let editor = registrar.create_role("editor", GUARD, Some("1")).await?;
        registrar
            .user(user(7).for_team(1))?
            .assign_role(&editor)
            .await?;
        registrar
            .role(&editor)
            .await?
            .give_permission_to("items.manage")
            .await?;
        registrar
            .user(user(7).for_team(1))?
            .give_permission_to("items.view")
            .await?;

        let team_one = PermissionSet::load(&registrar, user(7).for_team(1)).await?;
        assert!(team_one.allows("items.view"));
        assert!(team_one.allows("items.manage"));
        assert!(!team_one.allows("tenants.manage"));
        assert!(!team_one.allows("unknown.code"));

        registrar
            .user(user(7).for_team(2))?
            .give_permission_to("tenants.manage")
            .await?;
        let team_one = PermissionSet::load(&registrar, user(7).for_team(1)).await?;
        assert!(!team_one.allows("tenants.manage"));
        let team_two = PermissionSet::load(&registrar, user(7).for_team(2)).await?;
        assert!(team_two.allows("tenants.manage"));
        assert!(!team_two.allows("items.view"));
        assert!(!team_two.allows("items.manage"));

        let other = PermissionSet::load(&registrar, user(8).for_team(1)).await?;
        assert_eq!(other.names().count(), 0);

        let menu = Menu::new()
            .item(MenuItem::new("items", "Items", "/admin/items").can("items.manage"))
            .item(MenuItem::new("tenants", "Tenants", "/admin/tenants").can("tenants.manage"))
            .authorize(&team_one);
        let menu = serde_json::to_value(&menu).unwrap();
        assert_eq!(menu.as_array().unwrap().len(), 1);
        assert_eq!(menu[0]["id"], "items");
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_global_role_applies_in_the_team_it_is_assigned_in() {
    run(config(false), async |registrar| {
        registrar.create_permission("reports.view", GUARD).await?;
        let auditor = registrar.create_role("auditor", GUARD, None).await?;
        registrar
            .role(&auditor)
            .await?
            .give_permission_to("reports.view")
            .await?;
        registrar
            .user(user(3).for_team(5))?
            .assign_role(&auditor)
            .await?;

        assert!(
            PermissionSet::load(&registrar, user(3).for_team(5))
                .await?
                .allows("reports.view")
        );
        assert!(
            !PermissionSet::load(&registrar, user(3).for_team(6))
                .await?
                .allows("reports.view")
        );
        // With teams on and no team selected, only assignments without a team match.
        assert!(
            !PermissionSet::load(&registrar, user(3))
                .await?
                .allows("reports.view")
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn wildcards_cover_the_codes_they_imply() {
    run(config(true), async |registrar| {
        registrar.create_permission("items.*", GUARD).await?;
        registrar
            .create_permission("orders.view,export", GUARD)
            .await?;
        let subject = registrar.user(user(4).for_team(1))?;
        subject.give_permission_to("items.*").await?;
        subject.give_permission_to("orders.view,export").await?;

        let set = PermissionSet::load(&registrar, user(4).for_team(1)).await?;
        assert!(set.allows("items.manage"));
        assert!(set.allows("items.view"));
        assert!(set.allows("orders.export"));
        assert!(!set.allows("orders.delete"));
        assert!(!set.allows("tenants.manage"));
        // A malformed code is denied rather than an error.
        assert!(!set.allows("items..view"));
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn load_checked_applies_the_registrars_before_callback() {
    run(config(false), async |registrar| {
        registrar.create_permission("items.manage", GUARD).await?;
        let registrar =
            registrar.before(async |subject: Subject| Ok((subject.id == "1").then_some(true)));

        let admin =
            PermissionSet::load_checked(&registrar, user(1).for_team(1), ["items.manage"]).await?;
        assert!(admin.allows("items.manage"));
        assert!(
            !admin.allows("tenants.manage"),
            "codes not listed are denied"
        );

        let plain =
            PermissionSet::load_checked(&registrar, user(2).for_team(1), ["items.manage"]).await?;
        assert!(!plain.allows("items.manage"));

        // `load` does not run `before`.
        assert!(
            !PermissionSet::load(&registrar, user(1).for_team(1))
                .await?
                .allows("items.manage")
        );
        Ok(())
    })
    .await;
}

#[test]
fn allow_all_and_none() {
    assert!(PermissionSet::allow_all().allows("anything.at.all"));
    assert!(PermissionSet::allow_all().is_allow_all());
    assert!(!PermissionSet::none().is_allow_all());
    assert!(!PermissionSet::none().allows("items.view"));
    assert_eq!(PermissionSet::none().names().count(), 0);
}

#[laravel::test]
async fn a_team_while_teams_are_off_is_refused() {
    run(
        PermissionConfig {
            teams: false,
            ..PermissionConfig::default()
        },
        async |registrar| {
            // The table needs the team column for TeamRole; this only checks the subject.
            assert!(
                PermissionSet::load(&registrar, user(1).for_team(1))
                    .await
                    .is_err()
            );
            Ok(())
        },
    )
    .await;
}

#[laravel::test]
async fn permissions_of_another_guard_do_not_count() {
    run(config(false), async |registrar| {
        registrar.create_permission("items.manage", "api").await?;
        registrar.create_permission("items.manage", GUARD).await?;
        registrar
            .user(Subject::new(USER, 9, "api").for_team(1))?
            .give_permission_to("items.manage")
            .await?;

        assert!(
            PermissionSet::load(&registrar, Subject::new(USER, 9, "api").for_team(1))
                .await?
                .allows("items.manage")
        );
        assert!(
            !PermissionSet::load(&registrar, user(9).for_team(1))
                .await?
                .allows("items.manage")
        );
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn a_wildcard_held_through_a_role_covers_its_codes() {
    run(config(true), async |registrar| {
        registrar.create_permission("items.*", GUARD).await?;
        let editor = registrar.create_role("editor", GUARD, Some("1")).await?;
        registrar
            .role(&editor)
            .await?
            .give_permission_to("items.*")
            .await?;
        registrar
            .user(user(5).for_team(1))?
            .assign_role(&editor)
            .await?;

        let set = PermissionSet::load(&registrar, user(5).for_team(1)).await?;
        assert!(set.allows("items.view"));
        assert!(!set.allows("orders.view"));
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn without_wildcards_a_star_name_is_an_ordinary_name() {
    run(config(false), async |registrar| {
        registrar.create_permission("items.*", GUARD).await?;
        registrar
            .user(user(6).for_team(1))?
            .give_permission_to("items.*")
            .await?;

        let set = PermissionSet::load(&registrar, user(6).for_team(1)).await?;
        assert!(set.allows("items.*"));
        assert!(!set.allows("items.view"));
        Ok(())
    })
    .await;
}

#[laravel::test]
async fn load_checked_denies_a_malformed_code_with_wildcards_on() {
    run(config(true), async |registrar| {
        registrar.create_permission("items.*", GUARD).await?;
        registrar
            .user(user(2).for_team(1))?
            .give_permission_to("items.*")
            .await?;

        let set = PermissionSet::load_checked(
            &registrar,
            user(2).for_team(1),
            ["items..view", "items.view"],
        )
        .await?;
        assert!(!set.allows("items..view"));
        assert!(set.allows("items.view"));
        Ok(())
    })
    .await;
}

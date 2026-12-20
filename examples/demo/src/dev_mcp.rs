//! The development MCP server for coding agents (D248): the demo's pages and how a user key
//! becomes a request as that user. `XITEKIT_DEV_MCP=true cargo run -p xitekit-demo -- xitekit:mcp`
//! with `APP_ENV=local`, `CACHE_STORE=memory` and `SESSION_DRIVER=cookie`.

use laravel::auth::UserProvider;
use laravel::routing::RouteTable;
use laravel::testing::TestRequest;
use xitekit_laravel_rust::dev_mcp::{ActAs, DevMcpApp, DevPage, PageKind};

use crate::users::DemoUsers;
use crate::{catalog, pages};

pub struct DemoDevMcp;

impl DevMcpApp for DemoDevMcp {
    fn pages(&self, routes: &RouteTable) -> Vec<DevPage> {
        let manage = pages::MANAGE_ITEMS;
        [
            DevPage::of(routes, pages::dashboard, PageKind::Dashboard)
                .into_iter()
                .map(|page| page.menu(["Dashboard"]))
                .collect::<Vec<_>>(),
            DevPage::of(routes, pages::admin_items, PageKind::Table)
                .into_iter()
                .map(|page| page.menu(["Manage items"]).ability(manage))
                .collect(),
            DevPage::of(routes, pages::new_item, PageKind::Form)
                .into_iter()
                .map(|page| page.ability(manage))
                .collect(),
            DevPage::of(routes, pages::show_item, PageKind::Detail)
                .into_iter()
                .map(|page| page.ability(manage))
                .collect(),
            DevPage::of(routes, catalog::catalog, PageKind::Form)
                .into_iter()
                .map(|page| page.ability(manage))
                .collect(),
            DevPage::of(routes, catalog::edit_category, PageKind::Form)
                .into_iter()
                .map(|page| page.ability(manage))
                .collect(),
            DevPage::of(routes, pages::show_profile, PageKind::Auth),
        ]
        .concat()
    }

    fn act_as<'a>(&'a self, key: &'a str, request: TestRequest) -> ActAs<'a> {
        Box::pin(async move {
            let Ok(id) = key.parse::<i64>() else {
                return Ok(None);
            };
            let users = laravel::container::resolve::<DemoUsers>().await?;
            Ok(users.find(&id).await?.map(|user| request.acting_as(&user)))
        })
    }
}

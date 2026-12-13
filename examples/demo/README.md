# Demo

```sh
cd examples/demo                 # the base path: resources/views/app.html
cp .env.example .env
cargo run -- key:generate
cargo run -- migrate             # the SQLite catalog tables of the ModelOptions pages
cargo run                        # http://127.0.0.1:8000/login
```

Demo users (synthetic): `admin@example.test` and `viewer@example.test`, password `password`.
The demo keeps sessions and "remember me" tokens in memory (`SESSION_DRIVER=memory`), so a
restart logs everyone out; `DEMO_REMEMBER_ME=false` takes remember-me off the login page and
the login. Five failed logins a minute (per email and IP) throttle the next one: `303` back with
the message for the page, `429` for a JSON client. `APP_DEBUG=true` in `.env.example` is for
local use only.
`/dashboard` shows stat cards, an embedded table widget and, for the admin, a revenue stat and a
lazy table widget (`/_xk/dashboard/dashboard/widgets/top-items`). The viewer lacks
`admin.items.manage`: those widgets and the admin menu are absent, and `/admin/items`, the lazy
widget URL, the row action and the new-item form (`/admin/items/new`) answer 403. The items
table has filters (status, a price range, an async item filter at
`/_xk/table/admin.items/options/items`) and page sizes; an invalid filter value answers 422. The demo has no frontend build: its root view
(`resources/views/app.html`) asks Vite for `resources/js/app.ts` and gets nothing, so a first
visit is the HTML document with the page object and no script.
An item's detail page (`/admin/items/1`) links the item's manual through a signed URL (D134):
the page answer is exactly `no-store`, and `/media/item-manuals/{id}` checks the signature, the
policy and the scope on every request, answering every refusal it makes with the same bare
`404` (the two-factor guard answers a confined session first). A
bulk run's id is random, bound to the actor and login session (`bind_run`), and its poll and
run channel (`private-xk.run.{id}`, at `/broadcasting/auth` with `BROADCAST_CONNECTION=reverb`)
refuse any other session (D132).
`/admin/catalog` and `/admin/categories/{id}/edit` (admin only) serve `ModelOptions` sources
from the SQLite catalog (`examples/demo/src/catalog.rs`): brands, models (`multiple`, search
over name and code, depending on the brand) and a category tree whose parent picker leaves out
the category's own subtree.

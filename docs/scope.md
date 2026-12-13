# Scope and non-goals

xitekit is a toolkit for building admin and cabinet interfaces; products are built on it. The
line between the two is strict:

- **xitekit provides** the wire contract (the spec), the builders for pages, tables, forms,
  dashboards, detail pages and menus, the renderer support (the Inertia glue in
  `xitekit-laravel-rust`, the Vue renderer in xitekit-vue), security primitives (scopes,
  sealed handles, upload tokens, secure response headers, denial-test helpers), generic option
  sources over a table (`ModelOptions`), bridges to generic packages (spatie), and generic auth
  flows (sign-in, sign-out, password reset, and later a second-factor step).
- **xitekit never contains** product domain logic or business rules, storage of product data
  (its own tables are limited to generic toolkit state), delivery channels (Telegram, SMTP,
  SMS, push), integrations with outside services, or a product's pages and copy.
- **A product provides** its domain, data and actions, its channels and integrations, its
  scopes per resource, and its pages, built with the xitekit builders; anything the builders
  do not cover goes into the product's own custom pages.

When a feature could live on either side: if a second, unrelated product would use it as is,
it belongs in xitekit; if it names a product's data, rules or channels, it stays in the product.

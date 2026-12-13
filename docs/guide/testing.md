# Testing

Test helpers of the adapter (feature `testing`). Running the spec cases: [`../conformance.md`](../conformance.md).

## Testing

With the feature `testing`, `xitekit_laravel_rust::testing` checks xitekit pages on
laravel-rust's test responses. laravel-rust's `assert_inertia().component("Xitekit")` wants a
`resources/js/pages/Xitekit.vue` once that directory exists; `assert_xitekit()` checks the
component without it, and the schema's `kind`, `preset` and `id`:

```rust
use xitekit_laravel_rust::testing::{AssertXitekit, inertia_visit};

inertia_visit(app.get("/login"), "")   // the asset version: "" without a build
    .await
    .assert_xitekit()
    .kind("form")
    .preset("auth.login")
    .id("auth.login");
```

Failures name what differs and show the props; a `409` is reported as an asset-version
conflict. `.inertia()` gives laravel-rust's `AssertablePage` for the other prop assertions.

`assert_same_answer(&denied, &unknown)` and `assert_no_leak(&response, &markers)` check data
scoping (XIT-158): a key outside the actor's scope answers exactly as a key that does not
exist, and none of another actor's markers appear in the body or headers.

Tests that act as Inertia clients send `X-Inertia-Version` with the backend's current version
on every Inertia `GET` (D30): `inertia_visit(request, version)` does, and so do the demo's and
this repository's tests (the version is `""` there, as no build exists). Use the `version` of a
first visit's page (`assert_xitekit().page().version`) when the application has a build.

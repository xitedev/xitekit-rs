# CI

`.github/workflows/ci.yml` runs on every push to `main`, on pull requests into `main` from branches of this repository, and by hand (`workflow_dispatch`); owner decision 2026-12-15. `npm run check:all` (`scripts/check-all.sh`) runs the same checks locally and is the usual gate before a merge.

## Jobs

`validate` (every `check:*` with `XK_STRICT_DATA=1` on Node.js 22.23.5, licences, links, changelog guard), `license-check` (sha256 of `LICENSE`), `scrub` (`scripts/check-scrub.sh`), `gitleaks` (8.28.0, archive sha256 pinned in the workflow). The changelog guard compares the run's ref with `main`, so it means something only when the run is started on a branch; on `main` it passes trivially.

## Runner

Jobs run on the xitedev self-hosted runners (`runs-on: [self-hosted, linux, x64]`), each inside the same container image, the official `node:22.23.5-bookworm` pinned by digest in the workflow. No tool comes from the host: Node.js (asserted with its ICU and CLDR versions), git and curl are in the image, ripgrep and gitleaks are downloaded by their jobs with a pinned sha256, and the container is removed after the job. The workspace, the runner's temp directory (the job's `HOME`) and the action cache are host bind mounts; the npm cache and git config live in the container ("Host state"), and rule 1 (ephemeral runners) still matters. Jobs run as root in the container with most capabilities dropped and `no-new-privileges`. Registering runners and changing repository or organisation settings are owner steps; workflows hold no secrets.

`actions/checkout` v7 (Node 24) needs runner version 2.327.1 or later.

Rules for self-hosted runners on this public repository:

1. Ephemeral runners (one job, clean machine or container), no state between jobs.
2. Fork pull requests never run here: every job of `ci.yml` carries the fork guard `if: github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository`, there is no `pull_request_target`, and outside collaborators need approval (organisation setting). `pages.yml` stays manual.
3. `permissions: contents: read`, `persist-credentials: false`, no secrets.
4. Third-party actions pinned by full commit SHA (`actions/checkout` v7.0.1; Pages: `actions/upload-pages-artifact` v5.0.0, `actions/deploy-pages` v5.0.1) and the container image by digest; an organisation allowlist of actions is an owner setting.
5. Docker on the runner host (`container:` jobs need it). The runner mounts the Docker socket into every job container, so a job can control the host's Docker: only pushes to `main` and pull requests from this repository's branches run (rule 2), and the owner should run the runner with rootless Docker or one throwaway VM per job. The runner user has no sudo. Egress only to the hosts the jobs need: the Docker Hub registry (registry-1.docker.io, auth.docker.io, production.cloudflare.docker.com), registry.npmjs.org, github.com, api.github.com, objects.githubusercontent.com, release-assets.githubusercontent.com and codeload.github.com (actions, ripgrep and gitleaks release assets).
6. `timeout-minutes` on every job, `concurrency` cancels a superseded run.

## Host state

Every job of `ci.yml` and `pages.yml` runs in its container; nothing is shared with the host or between jobs
except what the GitHub runner itself bind-mounts into every job container: the work directory
(`/__w`, with the checkout, `_temp`, `_actions` and the tool cache `_tool`), the job's
`HOME` (`/github/home`) and `/var/run/docker.sock`. The workflows keep their own state off
those mounts: `GIT_CONFIG_GLOBAL`, `XDG_CACHE_HOME`, `NPM_CONFIG_CACHE` point into the container's `/tmp`, so
`git config --global` (the `safe.directory` step), caches and tools vanish with the
container. The checkout is cleaned (`git clean -ffdx`) by `actions/checkout` at the start of
every job. The Docker socket mount is added by the runner and cannot be removed from a
workflow; no job uses it (none runs `docker`), so the runner host should drop it (runner
container hooks, a Docker socket proxy, rootless Docker) or be one throwaway VM per job. That
is a runner setting, not a workflow one.

## Pages

`.github/workflows/pages.yml` (manual only, same runners and container) publishes the schemas at their `$id`, `https://xitedev.github.io/xitekit-spec/<version>/schema/<file>`, with an index page at the site root. `scripts/build-pages.mjs` (`npm run build:pages`) takes every `v<major>.<minor>.<patch>` tag and the `SPEC_VERSION` of `main` when it is a release without a tag yet; pre-releases are not published. Files are copied byte for byte. The build fails when a schema's `$id` is not its URL, a tag's `SPEC_VERSION` differs from its name, or `main` carries a tagged version whose schemas differ from the tag. Each run replaces the whole site, so every release needs its tag (`docs/versioning.md`). Only the `deploy` job gets `pages: write` and `id-token: write`, and it runs only on `main`; the `build` job reads only.

Done for `1.0.0` (tag `v1.0.0`, Pages enabled, site live at https://xitedev.github.io/xitekit-spec/1.0.0/). Steps 1 and 5 repeat after every later release; steps 2 to 4 were one-time owner settings:

1. Tag the release: `git tag -a v<version> <release commit> -m "xitekit-spec <version>" && git push origin v<version>` (after every release, before `SPEC_VERSION` moves on).
2. Settings → Pages → Build and deployment → Source: **GitHub Actions**.
3. Settings → Environments → `github-pages` (create it if it is not listed): Deployment branches and tags → **Selected branches and tags**, add the rule `main`. Required reviewers are optional.
4. If the organisation allowlists actions, also allow `actions/upload-pages-artifact`, `actions/deploy-pages` and `actions/upload-artifact` (used inside upload-pages-artifact v5.0.0). deploy-pages v5.0.1 needs a runner version with the node24 runtime.
5. Actions → Pages → Run workflow on `main`, and again after each later release tag.

Extra egress, needed only while the Pages workflow runs: the artifact and Pages services (`*.actions.githubusercontent.com`, `*.blob.core.windows.net`) and `api.github.com`.

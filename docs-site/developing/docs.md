# This guide

This guide is built from [`docs-site/`](https://github.com/s4njee/blackbird/tree/main/docs-site) with VitePress.

## Requirement: published on GitHub Pages

**The guide must be published on GitHub Pages, from `main`, at https://s4njee.github.io/blackbird/.** This is a requirement of the project (backlog-docs.md D1.1, plan.md E37.1), not a convenience:

- `.github/workflows/docs.yml` builds the site on every pull request that touches it, and on every push to `main` that touches the guide, the console or the server. On `main` it retakes the screenshots from that commit's console, builds the site and deploys it with GitHub's Pages actions.
- The repository's Pages source is **GitHub Actions**. Don't switch it to a branch: the deployed site would stop matching `main`.
- A broken link, a missing screenshot or a stale reference page fails the build, so a deployment never ships them.

## Keeping it current

A change users can see updates the guide in the same branch (plan.md §8):

- the page that describes it, and a line in the [changelog](../changelog) under "Unreleased";
- the screenshots, with `pnpm -C web/ui shots`, when the console looks different;
- the reference pages, by running the tests with `BLACKBIRD_UPDATE_DOCS=1`: they're generated from the code.

Preview locally with `pnpm -C docs-site dev`.

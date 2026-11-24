# ADR-0006: Solid 2 toolchain and primitives

- Status: accepted (W-S1)
- Date: 2026-11-24

## Context

M10 needs a client-rendered app that Go can serve as static assets. Solid 2 reached stable on November 16. Its renderer, compiler, router, and reactivity API differ from Solid 1.

## Decision

- Pin `solid-js` and `@solidjs/web` to 2.0.3. Use `@solidjs/vite-plugin` 3.0.1 and Vite 8.3.8. The legacy `vite-plugin-solid` 2.11.17 declares a Solid 1 peer dependency. Preserve JSX in TypeScript and use `@solidjs/web` as the JSX type source.
- Use `@solidjs/router` 2.0.1. It declares Solid 2 peers, supports a static route tree through `createRouter`, and handles plain anchors in the app. The four route families live in the client. Use the Vite plugin in its default mode and serve the output from Go.
- Use Vitest and jsdom with `@solidjs/testing-library` 1.0.0-rc.2. Its peer range includes Solid 2 and the new renderer. Test the production bundle with Playwright against the Go binary.

| Concern | Solid 2 API |
|---|---|
| Local state and row versions | `createSignal` returns an accessor and setter. Read through the accessor in JSX or a tracked computation. Writes go into a microtask batch. |
| Reactive objects | `createStore` from `solid-js` returns a property-tracked store and a setter that takes a mutable draft callback. Use the draft for writes and `snapshot` for a plain copy. |
| Derived values | `createMemo(compute, options?)` derives from tracked inputs. A promise returned by the computation enters the async graph. The previous value is initially undefined. |
| Effects and lifecycle | `createEffect(compute, effect)` tracks the compute phase. Its effect phase performs cleanup or external I/O and can return a disposer. Use `onSettled` for mount work that needs the DOM. |
| Async UI | `Loading` displays pending fallback content, `isPending` can flag existing content during updates, and `Errored` handles failures. |
| Context | `createContext` and `useContext` pass services or accessors down a tree. Use the context object as the JSX provider. |
| Explicit untracked reads | `untrack` reads a synchronous value without adding a dependency. Use it for intentionally one-time reads. |
| Batching | Consecutive writes batch by default. Use `flush()` only where imperative code or a test requires the updates to have drained synchronously. |

## Consequences

- Replace Solid 1's `solid-js/web` and `solid-js/store` imports, path-based store setters, `batch`, single-callback effects, `onMount`, and `Suspense` with the Solid 2 APIs above. Keep reactive reads inside JSX or tracked computations and keep writes out of component bodies and memo computations.
- Audit Solid integrations for the removed import paths and pre-2.0 semantics before adding them. The testing helper is a pinned release candidate.
- In the Linux smoke run, both Vitest cases passed and Chromium exercised direct entry, router navigation, and the liveness probe in 171 ms. Vite built the shell in 290 ms with 22.43 kB of gzipped JavaScript and 2.23 kB of gzipped CSS.
- Reproduce with `pnpm -C web/ui check`, `pnpm -C web/ui test`, `make -C web build`, and `pnpm -C web/ui e2e`. The component test exercises the renderer and checks a signal update after `flush()`. The browser smoke test exercises direct entry and client-side navigation.

[Solid 2 release](https://www.solidjs.com/blog/solid-2-0-the-long-hold/) · [Migration guide](https://docs.solidjs.com/migration/from-solid-1/) · [Router setup](https://docs.solidjs.com/routing/solid-router/setup/) · [Testing guide](https://docs.solidjs.com/guides/testing/)

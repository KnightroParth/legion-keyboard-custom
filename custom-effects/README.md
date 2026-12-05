# Extra & Archived Effects

These effects were removed from the built-in effect list to keep the app clean and focused, and preserved here for anyone who wants to use or reference them.

## Ready-to-Use Custom Effects (`.json`)

Download `lightning.json` or `fire.json`, then in the app click **Effect → Open** and select the downloaded file (you can also save it to your **Custom Effects** tab with `+`).

- [`lightning.json`](lightning.json) — Random-style zone lightning flashes with smooth fade-outs.
- [`fire.json`](fire.json) — Warm red/orange/amber flickering fire across all 4 zones.

CLI usage:
```sh
legion-kb-rgb custom-effect -p custom-effects/fire.json
```

## Archived Dynamic Effects (`legacy-modules/`)

`SystemMonitor` reads live CPU/RAM telemetry, so it cannot be represented as a static JSON keyframe file. Its original Rust implementation (alongside `lightning.rs` and `fire.rs`) is preserved in [`legacy-modules/`](legacy-modules/) for developers.

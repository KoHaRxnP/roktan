# Roktan Desktop UI

The React/Vite frontend for the Roktan desktop application.

## Development

```sh
npm install
npm run dev
```

## Build

```sh
npm run build
```

The interface detects the Tauri v2 bridge at runtime. The native command handlers
are intentionally not wired yet; without the bridge the app runs in preview mode
and clearly disables live controls. This keeps the UI usable for design iteration
without pretending that OBS is connected.

Expected native commands for the first vertical slice:

- `get_obs_status`
- `list_obs_scenes`
- `switch_obs_scene`

The command payloads and responses are provisional until the Tauri host is added.

# Roktan Desktop

The Tauri v2 desktop application with a React/Vite frontend and the Rust Roktan host.

## Prerequisites

- Node.js 22+
- Rust 1.85+
- Tauri v2 platform prerequisites: https://v2.tauri.app/start/prerequisites/

## Browser preview

```sh
npm install
npm run dev
``

## Desktop development

```sh
npm install
npm run tauri:dev
``

## Desktop build

```sh
npm run tauri:build
``

The native host creates a local SQLite database and a persistent workspace identity
in the operating system's application-data directory. OBS connects only after the
user selects **Connect OBS**.

Configuration:

- `ROKTAN_OBS_ENDPOINT`: WebSocket endpoint (default `ws://127.0.0.1:4455`)
- `ROKTAN_OBS_PASSWORD`: optional OBS WebSocket password

The native command bridge currently exposes OBS status, connect/disconnect, scene
listing, and scene switching. The event journal is populated in the host, while
rendering the event timeline in the UI is a subsequent integration step.

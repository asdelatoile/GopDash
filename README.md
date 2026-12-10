# GopDash

[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

<p align="center">
  <img src="frontend/static/app-icon.svg" alt="GopDash" width="160" />
</p>

Ultra-lightweight self-hosted dashboard. Single Docker container, drag & drop, widget resizing, YAML configuration reloaded by the backend without restart.

![GopDash dashboard preview](docs/dashboard-preview.png)

![Another dashboard example](docs/dashboard-preview-2.png)

![Dashboard with SiteWatcher and Home Assistant](docs/dashboard-preview-3.jpg)

## Stack

| Layer | Technology |
|-------|------------|
| Backend | Rust + Axum + Tokio |
| Frontend | SvelteKit 5 (static SPA) + TypeScript + Tailwind CSS |
| UI | shadcn-svelte style components + Bits UI + Lucide |
| Layout | Gridstack.js (drag & drop, resize) |
| Config | `config/` directory (split YAML), backend reload on file change |
| Docker API | Bollard |
| System metrics | sysinfo |
| Real-time | Server-Sent Events (SSE) |

## Quick start

```bash
# 1. Initialize (copies config.example/ to config/ — local folder, not versioned)
make init

# 2. Edit configuration (config/ is in .gitignore: API keys, passwords, etc.)
# config/app.yaml        → title, auth, theme, settings
# config/dashboard.yaml  → displayed widgets
# config/services.yaml   → weather, docker, bookmarks, rss, search_engines
# config/layout.yaml     → positions (auto-managed if persist_layout)

# 3. Run in dev (backend :8080 + frontend :5173)
make dev

# 4. Or in production with Docker
make docker
```

Access: **http://localhost:8080**

## Manual setup

```bash
# Backend
cargo new backend --name gopdash
cd backend
# Copy Cargo.toml and src/ from this repo

# Frontend
npm create svelte@latest frontend   # or: npx sv create frontend
cd frontend
npm install
npx shadcn-svelte@latest init       # additional UI components

# Config
cp -r config.example config
```

## Structure

```
GopDash/
├── backend/           # Rust API (Axum)
│   └── src/
│       ├── config.rs      # YAML parsing + file watcher reload
│       ├── routes/        # REST + SSE
│       ├── services/      # Docker, System, Weather, RSS
│       └── middleware/    # Session auth (cookie)
├── frontend/          # SvelteKit SPA
│   └── src/lib/
│       ├── components/    # Dashboard, widgets, UI
│       ├── stores/        # Config, SSE
│       └── api.ts         # API client
├── config.example/    # Config template (copied to config/ by 'make init')
│   ├── app.yaml           # Title, auth, theme, settings
│   ├── dashboard.yaml     # Displayed widgets
│   ├── services.yaml      # weather, docker, bookmarks, rss
│   └── layout.yaml        # Gridstack positions (auto-managed)
├── Dockerfile         # Multi-stage (Node + Rust + Debian slim)
├── docker-compose.yml
└── Makefile
```

### Configuration reload

Edit YAML files in `config/` while GopDash is running: the backend watches them and reloads configuration **without restarting** the server or container. API endpoints and background tasks use the updated settings on their next request.

The dashboard UI does not update automatically — after changing widgets, layout, theme, or similar settings, **refresh the browser** to apply them. Live data inside widgets (system metrics, Docker, Home Assistant, etc.) still updates via SSE or per-widget polling.

## Dashboard tabs

Optional multi-view dashboards. Define tabs in `config/dashboard.yaml`, then assign widgets with `tab: <id>`.

```yaml
tabs:
  - id: home
    title: Home
    icon: lucide:home
  - id: ops
    title: Ops
    icon: lucide:server

widgets:
  - type: weather
    id: weather-1
    tab: home
    title: Weather
  - type: docker
    id: docker-1
    tab: ops
    title: Containers
```

- With **0 or 1** tab, the tab bar is hidden (legacy single-view configs keep working).
- With **2+** tabs, a tab bar appears in the **app header**.
- Widgets without `tab` belong to the **first** tab.
- The active tab is remembered in the browser; layouts stay per widget id in `layout.yaml`.

## Available widgets

| Widget | Description | YAML config |
|--------|-------------|-------------|
| `system` | CPU, RAM, disks, temperatures | `type: system` |
| `docker` | Containers + start/stop/restart actions | `type: docker` |
| `docker-updates` | Docker image updates (pull + recreate + prune) | `type: docker-updates` |
| `docker-stack` | Grouped start/stop/restart for stacks | `type: docker-stack` + `stacks` |
| `weather` | OpenWeatherMap current + 5-day forecast | `type: weather` |
| `bookmarks` | Bookmark groups (+ optional health check) | `type: bookmarks` + `service_id` |
| `rss` | Recent RSS feeds | `type: rss` + `service_id` |
| `calendar` | Monthly calendar + clock (locale / timezone) | `type: calendar` + `show_today`, `show_outside_days`, `show_navigation` |
| `search` | Multi-engine web search | `type: search` + `service_id`, `target` |
| `jellyfin` | Now Playing + library counts | `type: jellyfin` + config in `services.yaml` |
| `home-assistant` | Sensors + switches (switch/light/input_boolean) | `type: home-assistant` + `switchs` / `sensors` |
| `sitewatcher` | [SiteWatcher](https://github.com/NikKurkov/sitewatcher) status-page summary | `type: sitewatcher` + `sitewatcher` in `services.yaml` |

### Linking services.yaml ↔ dashboard.yaml

The `bookmarks`, `rss`, and `search` widgets reference an entry in `services.yaml` via **`service_id`**:

| Widget | `service_id` points to |
|--------|------------------------|
| `bookmarks` | `bookmarks[].id` |
| `rss` | `rss[].id` |
| `search` | `search_engines[].id` |

Example — **services.yaml** (data):

```yaml
bookmarks:
  - id: media
    title: Media
    links:
      - name: Jellyfin
        url: https://jellyfin.local
        icon: sh:jellyfin

rss:
  - id: tech
    url: https://hnrss.org/frontpage

search_engines:
  - id: google
    name: Google
    url: https://www.google.com/search?q={query}
```

**dashboard.yaml** (widget):

```yaml
- type: bookmarks
  id: bookmarks-media      # widget id (layout only)
  title: Multimedia        # displayed title (free text)
  service_id: media        # ← bookmarks[].id

- type: rss
  id: rss-tech
  title: Hacker News
  service_id: tech         # ← rss[].id

- type: search
  id: search-google
  title: Google
  service_id: google       # ← search_engines[].id
```

### Locale and timezone

In `config/app.yaml`, under `settings`:

```yaml
settings:
  persist_layout: true
  locale: en-US          # BCP 47 — default: en-US; use fr-FR for French UI
  timezone: UTC          # IANA — Europe/Paris, America/New_York…
  grid:
    columns: 24          # Gridstack columns (default: 24)
    cell_height: 15      # cell height in px (default: 15)
```

These values are exposed via `/api/config` and used by widgets (dates, units, labels).

### UI language

Built-in catalogs: **English** (default) and **French**.

Set `settings.locale` in `config/app.yaml` — the language code before the region selects the catalog:

| `locale` | UI strings |
|----------|------------|
| `en-US`, `en-GB`, … | `frontend/src/locales/en.json` |
| `fr-FR`, `fr-CA`, … | `frontend/src/locales/fr.json` |

Dates and numbers still follow the full BCP 47 tag (e.g. `fr-FR` → French formatting). Widget titles in YAML are free text and are not translated.

To add another language, create `{lang}.json` with the same keys and register it in `frontend/src/lib/locale.ts`.

### Widget header

Common options on any widget in `config/dashboard.yaml`:

```yaml
- type: system
  id: system-1
  tab: home                      # optional — dashboard tab id (see Dashboard tabs)
  title: System
  show_header: true              # show title + icon (default: true)
  header_url: https://example.com  # optional — open this URL when clicking the header (new tab)
```

When `header_url` is set (and `show_header` is not `false`), the header title becomes a link.

### Search engines

Defined in `config/services.yaml` — one `search` widget = one engine (via `service_id`):

```yaml
search_engines:
  - id: google
    name: Google
    url: https://www.google.com/search?q={query}
    icon: sh:google
```

In `config/dashboard.yaml` (one widget per desired engine):

```yaml
- type: search
  id: search-google
  title: Google
  icon: sh:google
  service_id: google    # search_engines[].id
  target: new-tab       # new-tab | same-tab
```

### Bookmark health checks

For each link in `config/services.yaml` → `bookmarks`, enable HTTP monitoring:

```yaml
bookmarks:
  - id: media
    links:
      - name: Jellyfin
        url: https://jellyfin.local
        icon: sh:jellyfin
        health_check: true
      - name: Jackett
        url: http://192.168.1.200:9117/
        icon: sh:jackett
        health_check: true
        health_url: http://192.168.1.200:9117/UI/Login  # URL to probe (default: url)
        expected_status: 302   # otherwise 2xx = OK
        # insecure: true        # self-signed certificates
```

The `bookmarks` widget shows a green/red badge and latency. Refreshes according to `refresh_interval` in `app.yaml`.

### Docker updates

Dedicated widget to check if a new image is available and deploy it (pull + container recreate):

```yaml
- type: docker-updates
  id: docker-updates-1
  title: Updates
  icon: lucide:arrow-up-circle
  containers:
    - jellyfin
    - radarr
  show_all: false   # true = all containers
```

Badges: orange = update available. Only containers with an available update are listed (up to date or unknown status = hidden).

Checks are **cached** server-side (default: every **4 h**, configurable in `services.yaml` → `docker.refresh_hours`). The dashboard shows cached results; the **Refresh** button forces a new check (`?force=true`).

The widget also provides:
- **Refresh** — re-check for updates
- **Prune** (trash icon) — removes unused images (`docker image prune -a`), with confirmation and space reclaimed summary

### Docker stacks (grouped control)

Start, stop, or restart multiple containers or Compose stacks at once:

```yaml
- type: docker-stack
  id: docker-stack-1
  title: Stacks
  icon: lucide:layers
  stacks:
    - name: Webserver
      targets: [webserver]     # Compose project name
    - name: Mail
      targets: [mailpit]       # container name (partial match)
```

Each row shows **x/x active**, a status badge, and a tooltip listing containers. Reuses existing Docker APIs (start/stop/restart).

### Jellyfin widget

Server configuration in `config/services.yaml` (API key: Jellyfin → Dashboard → API Keys):

```yaml
jellyfin:
  url: https://jellyfin.local
  api_key: "your-api-key"
  # insecure: true   # self-signed certificates
```

Widget in `config/dashboard.yaml`:

```yaml
- type: jellyfin
  id: jellyfin-1
  title: Jellyfin
  icon: sh:jellyfin
  # header_url: https://jellyfin.local  # optional — makes the header open Jellyfin
  show_now_playing: true      # now playing sessions (default: true)
  show_library_counts: true   # movies / series / episodes (default: true)
  max_sessions: 3             # max number of sessions displayed
```

The backend proxies Jellyfin calls (`/Sessions`, `/Items/Counts`) and posters. Refreshes according to `refresh_interval` in `app.yaml`.

### SiteWatcher widget

Optional summary of a [SiteWatcher](https://github.com/NikKurkov/sitewatcher) **status page** (public JSON `/data?days=1|7|30`, not the signed-in dashboard).

In `config/services.yaml`:

```yaml
sitewatcher:
  url: http://xxx.xxx.xxx.xxx:8080/gopdash/data   # or …/gopdash (appends /data)
  days: 1                                       # 1 | 7 | 30
  # bearer_token: "******"                      # private status pages
  # insecure: true
```

Widget in `config/dashboard.yaml`:

```yaml
- type: sitewatcher
  id: sitewatcher-1
  title: SiteWatcher
  icon: lucide:activity
  header_url: http://xxx.xxx.xxx.xxx:8080/gopdash
  compact: true          # true = status banner only; false = + domains + sparkline
  # days: 7              # initial period (UI can switch 24h / 7d / 30d)
  # domains: [wegop]     # optional name filter
  # refresh_seconds: 60
```

The widget shows a **24h / 7d / 30d** period control (choice kept in the browser). The backend proxies and caches the status-page JSON. Parsing is defensive so minor schema differences on your instance still work.

### Home Assistant widget

Server configuration in `config/services.yaml` (long-lived token: Profile → Security → Long-lived access tokens):

```yaml
homeassistant:
  url: https://ha.local:8123
  access_token: "your-long-lived-token"
  # insecure: true   # self-signed certificates
```

Widget in `config/dashboard.yaml` — each widget lists the entities to display:

```yaml
- type: home-assistant
  id: ha-living-room
  title: Living room
  icon: sh:home-assistant
  switchs:
    - label: Living room light   # optional — defaults to HA friendly_name
      entity_id: switch.living_room
    - entity_id: light.kitchen   # switch, light, input_boolean…
  sensors:
    - label: Temperature
      entity_id: sensor.living_room_temperature
    - entity_id: sensor.living_room_humidity
  sensor_columns: 2   # sensor grid columns (default: 2)
  switchs_columns: 1  # switch grid columns (default: 1)
  refresh_seconds: 30 # state refresh interval (default: refresh_interval from app.yaml)
```

Sensors are read-only; switches are actionable (on/off). The HA token stays server-side; the frontend calls `/api/homeassistant/state` and `/api/homeassistant/switch`. Frontend polling and backend cache follow the widget's `refresh_seconds` (minimum 1 s, default: `refresh_interval` from `app.yaml`).

## REST API

| Endpoint | Method | Description |
|----------|--------|-------------|
| `/api/health` | GET | Healthcheck |
| `/api/config` | GET | Public configuration |
| `/api/config/layout` | PUT | Save layout to `config/layout.yaml` |
| `/api/docker/containers` | GET | List containers |
| `/api/docker/containers/{id}/start` | POST | Start |
| `/api/docker/containers/{id}/stop` | POST | Stop |
| `/api/docker/containers/{id}/restart` | POST | Restart |
| `/api/docker/updates` | GET | Image updates (`{ updates, checked_at }`; `?force=true` to force) |
| `/api/docker/containers/{id}/update` | POST | Pull + recreate container |
| `/api/docker/images/prune` | POST | Remove unused images (`docker image prune -a`) |
| `/api/system` | GET | System metrics |
| `/api/weather` | GET | Weather |
| `/api/bookmarks` | GET | Bookmarks |
| `/api/bookmarks/health` | GET | Health status for links with `health_check` (`?service_id=media`) |
| `/api/rss/{feed}` | GET | RSS articles |
| `/api/jellyfin/status` | GET | Jellyfin status (now playing, counts) |
| `/api/homeassistant/state` | GET | Sensor / switch states (`?widget_id=`) |
| `/api/homeassistant/switch` | POST | Turn entity on/off (`widget_id`, `entity_id`, `on`) |
| `/api/events` | GET (SSE) | Real-time updates |

## Adding a new widget

### 1. Backend — `config.rs`

Add a variant to the `WidgetConfig` enum:

```rust
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum WidgetConfig {
    // ...existing...
    MyWidget {
        id: String,
        title: Option<String>,
        x: i32, y: i32, w: i32, h: i32,
        // widget-specific fields
        custom_field: String,
    },
}
```

### 2. Backend — Service + route

Create `backend/src/services/my_widget.rs` and add a route in `routes/api.rs`.

### 3. Frontend — Types

Add the type in `frontend/src/lib/types.ts`:

```typescript
export type WidgetType = 'docker' | 'system' | ... | 'my-widget';
// + optional fields in WidgetConfig
```

### 4. Frontend — Component

Create `frontend/src/lib/components/widgets/MyWidget.svelte` and register it in `WidgetRenderer.svelte`.

### 5. Configuration

In `config/dashboard.yaml`:

```yaml
widgets:
  - type: my-widget
    id: my-widget-1
    title: My Widget
    custom_field: value
```

Positions (`x`, `y`, `w`, `h`) are stored in `config/layout.yaml` (automatically managed if `persist_layout: true`).

## Docker security

- Docker socket is mounted **read-only** (`:ro`) in docker-compose
- Start/stop/restart actions go through the Rust API (no direct browser access)
- Optional auth via login page (`/login`) and session cookie — configured in `config/app.yaml`
- `no-new-privileges` enabled on the container

## Environment variables

| Variable | Default | Description |
|----------|---------|-------------|
| `CONFIG_DIR` | `config` | Configuration directory (`app.yaml`, `dashboard.yaml`, `services.yaml`, `layout.yaml`) |
| `STATIC_DIR` | `./static` | SvelteKit static files |
| `HOST` | `0.0.0.0` | Listen address |
| `PORT` | `8080` | HTTP port |
| `RUST_LOG` | `gopdash=info` | Log level |

The backend loads `CONFIG_DIR` if it exists. Otherwise, it can fall back to a single file via `CONFIG_PATH` (legacy mode, not recommended).

## Production build

```bash
make build          # Frontend + backend release
make run            # Run local binary
make docker         # Optimized Docker container
```

The Dockerfile produces an image of ~50–80 MB (Debian slim + stripped Rust binary + gzipped static assets).

At runtime, consumption stays very low (e.g. ~6 MB RAM, near-zero CPU at idle):

![GopDash container CPU / RAM usage](docs/docker-metrics.png)

## Development

```bash
make docker-stop    # free port 8080 if container is already running
make dev-stop       # kill a local gopdash process on :8080
make dev-backend    # Rust only (port 8080)
make dev-frontend   # Vite dev server (port 5173, proxies /api)
make check          # cargo check + svelte-check
make clean          # cleanup
```

In dev, open **http://localhost:5173** (the frontend proxies `/api` to the backend).

Local prerequisites:
- **Docker Desktop** running for the Docker widget (socket auto-detected on macOS: `~/.docker/run/docker.sock`)
- `npm install` at the repo root (npm workspace, not only in `frontend/`)

## Libraries used

### Backend (Rust)

| Library | Role |
|---------|------|
| [Axum](https://github.com/tokio-rs/axum) | HTTP framework / REST API |
| [Tokio](https://tokio.rs/) | Async runtime |
| [Tower HTTP](https://github.com/tower-rs/tower-http) | Middleware (static files, compression, tracing) |
| [Bollard](https://github.com/fussybeaver/bollard) | Docker API client |
| [sysinfo](https://github.com/GuillaumeGomez/sysinfo) | System metrics (CPU, RAM, disks) |
| [reqwest](https://github.com/seanmonstar/reqwest) | HTTP client (weather, geocoding) |
| [rss](https://github.com/rust-syndication/rss-rs) | RSS feed parsing |
| [serde](https://serde.rs/) / [serde_yaml](https://github.com/dtolnay/serde-yaml) | YAML config serialization |
| [notify](https://github.com/notify-rs/notify) | Config file watching (backend reload) |
| [tracing](https://github.com/tokio-rs/tracing) | Structured logging |
| [chrono](https://github.com/chronotope/chrono) | Dates and times |

### Frontend (TypeScript / Svelte)

| Library | Role |
|---------|------|
| [SvelteKit](https://kit.svelte.dev/) / [Svelte 5](https://svelte.dev/) | UI framework (static SPA) |
| [Vite](https://vite.dev/) | Bundler and dev server |
| [Tailwind CSS](https://tailwindcss.com/) | Utility-first styles |
| [GridStack.js](https://gridstackjs.com/) | Drag & drop widget grid |
| [Bits UI](https://bits-ui.com/) | Headless components (shadcn-svelte base) |
| [Lucide](https://lucide.dev/) | SVG icons |
| [mode-watcher](https://github.com/svecosystem/mode-watcher) | Light / dark theme handling |
| [clsx](https://github.com/lukeed/clsx) / [tailwind-merge](https://github.com/dcastil/tailwind-merge) | CSS class composition |

### External services and resources

| Resource | Usage |
|----------|-------|
| [Open-Meteo](https://open-meteo.com/) | Weather data (no API key required) |
| [selfh.st/icons](https://selfh.st/icons/) | Self-hosted application icons |
| [lucide-static](https://github.com/lucide-icons/lucide-static) (CDN) | Configurable Lucide icons |

## License

MIT — see [LICENSE](LICENSE).

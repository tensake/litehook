![Litehook](./docs/banner.png)

[![Rust](https://img.shields.io/badge/Rust-%23000000.svg?e&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Docker](https://img.shields.io/badge/Docker-2496ED?logo=docker&logoColor=fff)](https://hub.docker.com/r/kitfc/litehook)
[![Build Status](https://img.shields.io/github/actions/workflow/status/tensake/litehook/test.yml)](https://github.com/tensake/litehook/actions)
[![Release](https://img.shields.io/github/v/release/tensake/litehook)](https://github.com/tensake/litehook/releases)
[![Ask DeepWiki](https://deepwiki.com/badge.svg)](https://deepwiki.com/tensake/litehook)

Litehook is a self-hosted social media monitoring tool and webhook server built with Rust. It supports public and private channels, private groups, DMs, and user status/profile monitoring via a Telegram self-bot, as well as account-free public channel scraping. Includes an embedded web dashboard, reusable account management, SOCKS5 proxy support, a REST API, and Docker deployment.

## Dashboard Screenshot

![Dashboard Screenshot](./docs/dashboard.png)

## Features

Telegram support has both scraper and self-bot support, meaning you can use your account in telegram to listen to Private Groups and DMs and use Scraper to monitor Public channels that have preview for web enabled by using poll-based scraping.

| Platform | Scraper Support | Self-Bot Support |
| -------- | --------------- | ---------------- |
| Telegram | ✅              | ✅               |

## Quick start

1. Create `docker-compose.yml`:

   ```yaml
   services:
     litehook:
       image: ghcr.io/tensake/litehook:latest
       container_name: litehook
       ports:
         - "4101:4101"
       environment:
         - WEBHOOK_SECRET=put_something_random_here
       volumes:
         - ./data:/data:rw
       restart: unless-stopped
   ```

2. Run `docker compose up -d`.

3. Open <http://localhost:4101/> to see the dashboard.

## How it works

Litehook monitors sources in two ways:

- Telegram Scraper polls public `t.me/s/<channel>` pages at a set interval and delivers a webhook for each new post.
- Telegram Client connects via TDLib using a saved account from the **Accounts** tab to stream real-time events.

Listeners can be created, edited, or toggled on/off from the dashboard or REST API. See the [Webhook Documentation](#webhook-documentation) and [Environment Variables](#environment-variables) sections below for setup details.

## Build from source

### Requirements

- [Rust](https://rust-lang.org/tools/install/) version 1.93.0 or higher
- [Cargo](https://doc.rust-lang.org/cargo/getting-started/installation.html) version 1.93.0 or higher
- [Node.js](https://nodejs.org/) version 22 or higher (you can also use Bun instead)
- **Libraries**: libssl3, libstdc++6, libc++1, glibc >= 2.38

> [!TIP]
> You can install Rust and Cargo by using [rustup](https://rustup.rs/).

### Build and run with

First build the web dashboard, then run Litehook:

```bash
cd web
npm ci
npm run build
cd ..
cargo run --release
```

## Environment Variables

Environment variables used by litehook, for example in your `.env` file in the same directory as the litehook binary.

| Environment Variable | Description                                                 |
| -------------------- | ----------------------------------------------------------- |
| PORT                 | Port for web interface, default is `4101`                   |
| WEBHOOK_SECRET       | Webhook secret in `x-secret` header                         |
| PROXY_LIST_URL       | URL to SOCKS5 proxy list                                    |
| DB_PATH              | Path to SQLite database file, default is `data/litehook.db` |

> [!TIP]
> You can try using [IPLocate proxy list](https://github.com/iplocate/free-proxy-list).
> Be aware that proxy can be slow and timeout the HTTP request.

## Webhook Documentation

Every source delivers webhooks via `POST` using the same v1 JSON envelope. Your receiver must return a `2xx` HTTP status code; otherwise Litehook retries 4 additional times with exponential backoff (`1s`, `2s`, `4s`, `8s`). For scraped posts, data is persisted to SQLite before delivery so a dropped webhook won't re-trigger duplicates.

### Headers

| Header | Description |
| --- | --- |
| `x-secret` | Value of `WEBHOOK_SECRET` — **verify this on your server before trusting the payload** |
| `x-event` | Event type (e.g. `message.created`, `user.status`) |
| `x-delivery-id` | Unique UUID matching the envelope `id`, useful for deduplicating retries |

### Envelope Format

```json
{
  "version": 1,
  "id": "550e8400-e29b-41d4-a716-446655440000",
  "timestamp": "2026-12-26T17:25:10Z",
  "source": {
    "id": "tech_news",
    "kind": "telegram_client",
    "platform": "telegram"
  },
  "event": "message.created",
  "data": { ... }
}
```

### Event Types

- **`message.created`** — emitted for every new message/post (from both `telegram_scraper` and `telegram_client`; `channel` is included when available from the scraper):
  ```json
  {
    "id": "channel_id/123",
    "chat_id": "channel_id",
    "message_id": "123",
    "author": "Author",
    "text": "Hello world",
    "media": ["https://..."],
    "reactions": [{ "emoji": "♥", "count": "35" }],
    "views": "13.4K",
    "date": "2026-03-04T12:00:00Z",
    "channel": {
      "id": "channel_id",
      "name": "Channel Name",
      "image": "https://...",
      "counters": {
        "subscribers": "1.2M",
        "photos": "392",
        "videos": "104",
        "links": "39"
      },
      "description": "Channel bio"
    }
  }
  ```
- **`message.edited`** — `{ "chat_id", "message_id", "text", "media" }`
- **`message.deleted`** — `{ "chat_id", "message_ids": [...], "is_permanent": true }`
- **`user.status`** — `{ "user_id", "status": "online" | "offline" | "recently" | "last_week" | "last_month" | "empty", "expires"?, "was_online"? }`
- **`user.profile`** — `{ "user_id", "changes": { "first_name"?, "last_name"?, "usernames"?, "profile_photo_id"?, "bio"?: { "old", "new" } } }`
- **`chat.action`** — `{ "chat_id", "sender_id", "action" }`
- **`chat.title`** — `{ "chat_id", "title" }`
- **`chat.photo`** — `{ "chat_id", "photo_id" }`

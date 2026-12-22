# Lux

A modular Windows browser. Rust owns navigation policy and the window. WebView2 owns rendering, networking, cookies, site history and JavaScript. Keep the toolbar separate from untrusted pages. Only the toolbar gets an IPC handler. Tao dispatches UI work on the main thread. Tokio handles local storage away from that thread.

## Six checkpoints

1. Workspace and navigation contracts. Desktop depends on core and filter. Filter depends on core.
2. Resolve address bar input and search terms with URL encoding.
3. Parse a small host filter format with explicit exceptions and boundary tests.
4. Compose a native window, trusted toolbar and isolated web content.
5. Add tabs and persistent bookmarks.
6. Verify startup, navigation and storage. Build a Windows executable and document limits.

Each checkpoint must pass cargo check --workspace and cargo test --workspace.

## Run Lux

Use Windows with the Microsoft Edge WebView2 Runtime installed. Open target\release\lux.exe after building with a current Rust MSVC toolchain.

```powershell
cargo build --locked --release
.\target\release\lux.exe
```

Type a URL or search in the address bar. Bare domains use HTTPS. Localhost, 127.0.0.1 and [::1] default to HTTP. Searches go to DuckDuckGo. Use + for a tab, × to close a tab, the star to bookmark the current page, and Home to see bookmarks. Each tab has independent Back, Forward and Reload controls. Home covers the current page, which may keep playing audio. Tabs share web storage and cookies.

## Local data

Lux keeps its WebView2 profiles in %LOCALAPPDATA%\Lux\Web and %LOCALAPPDATA%\Lux\Toolbar. Bookmarks are plain URLs, including any query strings, in %LOCALAPPDATA%\Lux\bookmarks.json. Keep one Lux process open at a time to avoid competing writes. Tabs are discarded on exit.

To enable navigation filtering, create %LOCALAPPDATA%\Lux\hosts.txt as UTF-8 without a BOM and restart. For example, the following rules block example.org and its subdomains except for docs.example.org and descendants.

```text
! Example
||example.org^
@@||docs.example.org^
```

Plain domains also work. The most specific domain wins. Later entries replace earlier entries for the same host. Invalid rules disable the list and produce a startup warning. This is a navigation filter only. It does not intercept ads, scripts or other page resources.

## Preview limits

WebView2 supplies the engine. Lux blocks downloads and new windows, including links that require a separate window. There is no extension manager, private mode, session restore, browser-wide shortcut handler or automatic Lux updater. The executable is unsigned. This preview has no independent security audit.

## Verification

```powershell
cargo fmt --all --check
cargo check --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

For a manual smoke test, open a second tab, choose Rust, compare the page and address bar, then star it. Restart Lux, open the saved link and toggle the star again. Click Home and verify that the bookmark is gone.

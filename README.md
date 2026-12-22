# Lux 0.3

A modular Windows browser. Rust owns navigation policy and the window. WebView2 owns rendering, networking, cookies, site history and JavaScript. Keep the toolbar separate from untrusted pages. Only the toolbar gets an IPC handler. Tao dispatches UI work on the main thread. Tokio handles local storage away from that thread.

## Initial six checkpoints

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

## Themes, links and downloads

Lux starts in dark mode. Use the sun or moon at the right of the toolbar to switch themes. Lux saves your choice in %LOCALAPPDATA%\Lux\theme.txt and signals the preferred color scheme to sites. Sites may choose their own colors.

Right-click an HTTP(S) link and choose **Open link in new tab**. User-initiated new-window links also open in their own tabs. Lux opens the destination URL independently, without a shared JavaScript opener or form POST data. Unsolicited popups are suppressed.

Click the download arrow to see file paths, progress and controls across tabs for this session. Pause, resume where available, or cancel. WebView2 handles file destinations, prompts and warnings. Keep Lux open until downloads finish. Files stay on disk after the session ends.

## Built-in ad and tracker protection

Lux uses [Brave's adblock-rust](https://github.com/brave/adblock-rust) under MPL 2.0. WebView2 requests are checked locally against network rules from [EasyList](https://easylist.to/easylist/easylist.txt) and [EasyPrivacy](https://easylist.to/easylist/easyprivacy.txt). The shield shows a session request count. No extension or proxy is required. Filtering depends on which requests the runtime exposes. Lux adds a local YouTube script on selected HTTPS hosts. It hides promoted slots and removes separate ad metadata from recognized initial player data and same-origin player JSON responses. It leaves the media stream intact. Some ads, including ads embedded in the video itself, may still play.

The unmodified snapshots in crates/filter/lists are by [The EasyList authors](https://easylist.to/), used under [CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/) per [the list licence](https://easylist.to/pages/licence.html). Each header records its version. Lux uses bundled lists as a fallback. With no valid cache or after 24 hours it automatically fetches both lists from easylist.to over HTTPS in the background. The provider receives the connection IP and Lux version. Validated rules are saved as %LOCALAPPDATA%\Lux\filters.json and applied to new requests in all tabs. A failed check keeps existing rules and retries in an hour while running. Hover the shield to see versions and status. This updates network lists only. The YouTube-specific script ships with Lux.

## Local data

Lux keeps its WebView2 profiles in %LOCALAPPDATA%\Lux\Web and %LOCALAPPDATA%\Lux\Toolbar. Bookmarks are plain URLs, including any query strings, in %LOCALAPPDATA%\Lux\bookmarks.json. Keep one Lux process open at a time to avoid competing writes. Tabs are discarded on exit.

To enable navigation filtering, create %LOCALAPPDATA%\Lux\hosts.txt as UTF-8 without a BOM and restart. For example, the following rules block example.org and its subdomains except for docs.example.org and descendants.

```text
! Example
||example.org^
@@||docs.example.org^
```

Plain domains also work. The most specific domain wins. Later entries replace earlier entries for the same host. Invalid rules disable the list and produce a startup warning. These local rules apply to navigation and resource requests. A local exception only overrides other local rules. The bundled ad blocker is independent.

## Preview limits

Lux requires an up-to-date WebView2 Runtime supporting ICoreWebView2_22. There is no extension manager, private mode, session restore, browser-wide shortcut handler or automatic Lux updater. The executable is unsigned. This preview has no independent security audit.

## Verification

```powershell
cargo fmt --all --check
cargo check --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

For a manual smoke test, open a second tab, choose Rust, compare the page and address bar, then star it. Restart Lux, open the saved link and toggle the star again. Click Home and verify that the bookmark is gone.


## Diagnostics

See [the Windows audit and RAM guide](AUDIT.md) for profiling, command-line checks and the WebView2 checklist. Run the offline YouTube fixtures with Node.js and verify official upstream lists separately with the opt-in network test.

```powershell
node --test crates/desktop/tests/youtube.mjs
cargo test -p lux check_upstream -- --ignored --nocapture
```

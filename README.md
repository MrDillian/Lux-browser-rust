# Lux 0.4

> **Experimental preview.** Lux has had no independent security audit. Do not rely on it as your everyday browser or for sensitive accounts. The code was largely written with AI tools under human direction.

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

Type a URL or search in the address bar. Bare domains use HTTPS. Localhost, 127.0.0.1 and [::1] default to HTTP. Searches go to DuckDuckGo. Use + for a tab, × to close a tab, the star to bookmark the current page, and Home to see bookmarks. Each tab has independent Back, Forward and Reload controls. Blank tabs do not start a content WebView. Home closes the current page, stops playback and clears that tab’s back/forward history. Use + to see the home page while keeping the existing tab. Tabs share web storage and cookies.

## Themes, links and downloads

Lux starts in dark mode. Use the sun or moon at the right of the toolbar to switch themes. Lux saves your choice in %LOCALAPPDATA%\Lux\theme.txt and signals the preferred color scheme to sites. Sites may choose their own colors.

Right-click an HTTP(S) link and choose **Open link in new tab**. User-initiated new-window links also open in their own tabs. Lux opens the destination URL independently, without a shared JavaScript opener or form POST data. Unsolicited popups are suppressed.

Click the download arrow to see file paths, progress and controls across tabs for this session. Pause, resume where available, or cancel. If a file is fully received but not finished, WebView2 may be waiting for you to keep or delete it. Choose **Review** to return to its tab and open that prompt. WebView2 handles file destinations, prompts and warnings. Keep the originating tab and Lux open until downloads finish. The manager keeps active or resumable operations and up to 64 recent terminal records. Files stay on disk after the session ends.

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

Known gaps:

- YouTube ads are not reliably blocked.
- If the toolbar process crashes, Lux must be restarted.
- Tab buttons use list positions, so a quick second click on × can close the neighbouring tab.
- One failed status read can drop a running download from the manager.
- Links that open other apps, such as mailto:, are cancelled.

Microsoft Defender SmartScreen is left enabled for web content. It may send information about visited addresses and downloads to Microsoft.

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
node --test crates/desktop/tests/youtube.mjs crates/desktop/tests/toolbar.mjs
cargo test -p lux check_upstream -- --ignored --nocapture
```

## Toolbar boundary and memory

The embedded toolbar uses a fresh random capability per controller and an ordered, typed message protocol. Only that document has privileged IPC. Browser pages have host objects, web messages and DevTools disabled. The two data folders remain separate.

Every content page owns a registration guard. It unregisters Lux callbacks and the resource filter on the UI thread before Wry releases the WebView. The download manager stores display metadata for completed transfers and polls only while operations remain live.

See [the paired 10-minute stress test](verification/STRESS.md) for reproduction, results and limits. This covers repeated local page loads and closes. It does not characterize video playback or all website behavior.

## Contributors

- [MrDillian](https://github.com/MrDillian): project owner, direction and hands-on testing
- [ChatGPT / Codex](https://github.com/codex) (OpenAI): AI contributor, original versions of Lux
- [Claude](https://github.com/claude) (Anthropic): AI contributor, code review, reliability fixes and download review

## Licence

Lux source code is available under the [MIT License](LICENSE). The filter lists in crates/filter/lists are not covered by it. They remain by The EasyList authors under CC BY-SA 3.0, as described above. Dependencies keep their own licences.

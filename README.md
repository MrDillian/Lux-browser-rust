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
